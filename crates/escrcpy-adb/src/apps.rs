use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use tokio_util::sync::CancellationToken;

use crate::sync::shell_quote;
use crate::{AdbClient, AdbError, AndroidAppInfo, DeviceDetails, DisplayGeometry, Result};

/// Parses `wm size` output, preferring `Override size` over `Physical size`.
pub fn parse_wm_size(raw: &str) -> (u32, u32) {
    let mut physical = (0u32, 0u32);
    let mut override_sz = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Override size:") {
            if let Some(wh) = parse_wxh(rest) {
                override_sz = Some(wh);
            }
        } else if let Some(rest) = trimmed.strip_prefix("Physical size:")
            && let Some(wh) = parse_wxh(rest)
        {
            physical = wh;
        }
    }
    override_sz.unwrap_or(physical)
}

fn parse_wxh(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.trim().split_once('x')?;
    let w = w.trim().parse::<u32>().ok()?;
    let h = h.trim().parse::<u32>().ok()?;
    Some((w, h))
}

/// Parses `wm density` output, preferring `Override density` over `Physical density`.
pub fn parse_wm_density(raw: &str) -> Option<u32> {
    let mut physical = None;
    let mut override_d = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Override density:") {
            override_d = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("Physical density:") {
            physical = rest.trim().parse::<u32>().ok();
        }
    }
    override_d.or(physical)
}

/// Parses rotation (`0..=3`) from `dumpsys window displays` / `dumpsys input` output.
pub fn parse_rotation(raw: &str) -> u8 {
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(idx) = trimmed.find("mCurrentRotation=") {
            let val = &trimmed[idx + "mCurrentRotation=".len()..];
            let token = val.split_whitespace().next().unwrap_or("");
            return match token {
                "ROTATION_90" | "1" => 1,
                "ROTATION_180" | "2" => 2,
                "ROTATION_270" | "3" => 3,
                _ => 0,
            };
        }
        if let Some(idx) = trimmed.find("Orientation:") {
            let val = trimmed[idx + "Orientation:".len()..].trim();
            if let Ok(num) = val
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap_or("")
                .parse::<u8>()
            {
                return num.min(3);
            }
        }
        if let Some(idx) = trimmed.find("orientation=") {
            let val = &trimmed[idx + "orientation=".len()..];
            if let Ok(num) = val
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap_or("")
                .parse::<u8>()
            {
                return num.min(3);
            }
        }
    }
    0
}

/// Parses `dumpsys battery` into `(level_percent, is_charging)`.
pub fn parse_battery(raw: &str) -> (Option<u8>, bool) {
    let mut level: Option<u32> = None;
    let mut scale: u32 = 100;
    let mut ac = false;
    let mut usb = false;
    let mut wireless = false;
    let mut status_charging = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            match k {
                "AC powered" => ac = v.eq_ignore_ascii_case("true"),
                "USB powered" => usb = v.eq_ignore_ascii_case("true"),
                "Wireless powered" => wireless = v.eq_ignore_ascii_case("true"),
                "level" => level = v.parse::<u32>().ok(),
                "scale" => {
                    if let Ok(s) = v.parse::<u32>()
                        && s > 0
                    {
                        scale = s;
                    }
                }
                // BatteryManager.BATTERY_STATUS_CHARGING = 2
                "status" if v == "2" => {
                    status_charging = true;
                }
                _ => {}
            }
        }
    }

    let pct = level.map(|l| ((l.saturating_mul(100)) / scale).min(100) as u8);
    (pct, ac || usb || wireless || status_charging)
}

/// Parses `ip -o -4 addr show` output, preferring `wlan0` over other non-loopback interfaces.
pub fn parse_ip_address(raw: &str) -> Option<String> {
    let mut wlan_ip = None;
    let mut fallback_ip = None;

    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        // Format: `2: eth0    inet 192.168.32.3/20 brd ...`
        let Some(inet_pos) = parts.iter().position(|&p| p == "inet") else {
            continue;
        };
        let Some(cidr) = parts.get(inet_pos + 1) else {
            continue;
        };
        let ip = cidr.split('/').next().unwrap_or("").trim();
        if ip.is_empty() || ip.starts_with("127.") {
            continue;
        }
        let iface = parts.get(1).copied().unwrap_or("");
        if iface.starts_with("wlan") {
            wlan_ip = Some(ip.to_string());
            break;
        }
        if fallback_ip.is_none() {
            fallback_ip = Some(ip.to_string());
        }
    }

    wlan_ip.or(fallback_ip)
}

/// Parses `pm list packages -f` output into `(package_name, apk_path)` pairs.
pub fn parse_pm_packages(raw: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("package:") else {
            continue;
        };
        if let Some((path, pkg)) = rest.rsplit_once('=') {
            let pkg = pkg.trim();
            if !pkg.is_empty() {
                out.push((pkg.to_string(), Some(path.trim().to_string())));
            }
        } else {
            let pkg = rest.trim();
            if !pkg.is_empty() {
                out.push((pkg.to_string(), None));
            }
        }
    }
    out
}

/// Parses `dumpsys package packages | grep -E 'Package \[|versionName='` output into a version map.
pub fn parse_package_versions(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut current_pkg: Option<String> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Package [")
            && let Some((pkg, _)) = rest.split_once(']')
        {
            current_pkg = Some(pkg.to_string());
        } else if let Some(ver) = trimmed.strip_prefix("versionName=")
            && let Some(pkg) = current_pkg.take()
        {
            let v = ver.trim();
            if !v.is_empty() {
                map.insert(pkg, v.to_string());
            }
        }
    }
    map
}

/// Parses `pm path <pkg>` output, preferring `base.apk` when split APKs exist.
pub fn parse_pm_path(raw: &str) -> Option<String> {
    let mut first = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(path) = trimmed.strip_prefix("package:") {
            let path = path.trim();
            if path.ends_with("/base.apk") {
                return Some(path.to_string());
            }
            if first.is_none() && !path.is_empty() {
                first = Some(path.to_string());
            }
        }
    }
    first
}

fn extract_section<'a>(raw: &'a str, marker: &str, next_markers: &[&str]) -> &'a str {
    let Some(start) = raw.find(marker) else {
        return "";
    };
    let after = &raw[start + marker.len()..];
    let mut end = after.len();
    for m in next_markers {
        if let Some(pos) = after.find(m) {
            end = end.min(pos);
        }
    }
    after[..end].trim()
}

impl AdbClient {
    /// Collects rich device metadata (manufacturer/brand, model, Android version, SDK,
    /// screen resolution, battery status, and IP address) in a single batched shell query.
    pub async fn device_details(&self, serial: &str) -> Result<DeviceDetails> {
        let script = "\
            echo __MANUF__; getprop ro.product.manufacturer; \
            echo __BRAND__; getprop ro.product.brand; \
            echo __MODEL__; getprop ro.product.model; \
            echo __REL__; getprop ro.build.version.release; \
            echo __SDK__; getprop ro.build.version.sdk; \
            echo __WMSIZE__; wm size; \
            echo __BATT__; dumpsys battery; \
            echo __IP__; ip -o -4 addr show";

        let raw = self.shell_exec(serial, script).await?;
        let markers = [
            "__MANUF__",
            "__BRAND__",
            "__MODEL__",
            "__REL__",
            "__SDK__",
            "__WMSIZE__",
            "__BATT__",
            "__IP__",
        ];

        let manuf = extract_section(&raw, "__MANUF__", &markers[1..]);
        let brand = extract_section(&raw, "__BRAND__", &markers[2..]);
        let model = extract_section(&raw, "__MODEL__", &markers[3..]);
        let release = extract_section(&raw, "__REL__", &markers[4..]);
        let sdk_raw = extract_section(&raw, "__SDK__", &markers[5..]);
        let wmsize_raw = extract_section(&raw, "__WMSIZE__", &markers[6..]);
        let batt_raw = extract_section(&raw, "__BATT__", &markers[7..]);
        let ip_raw = extract_section(&raw, "__IP__", &[]);

        let manufacturer = if manuf.is_empty() {
            brand.to_string()
        } else {
            manuf.to_string()
        };
        let sdk_version = sdk_raw.trim().parse::<u32>().unwrap_or(0);
        let (screen_width, screen_height) = parse_wm_size(wmsize_raw);
        let (battery_level, battery_charging) = parse_battery(batt_raw);
        let ip_address = parse_ip_address(ip_raw);

        Ok(DeviceDetails {
            serial: serial.to_string(),
            manufacturer,
            model: model.to_string(),
            android_version: release.to_string(),
            sdk_version,
            screen_width,
            screen_height,
            battery_level,
            battery_charging,
            ip_address,
        })
    }

    /// Alias for [`AdbClient::device_details`].
    pub async fn get_device_details(&self, serial: &str) -> Result<DeviceDetails> {
        self.device_details(serial).await
    }

    /// Queries screen resolution, density, and surface rotation (`wm size`, `wm density`,
    /// `dumpsys window displays`, `dumpsys input`).
    pub async fn display_geometry(&self, serial: &str) -> Result<DisplayGeometry> {
        let script = "\
            echo __WMSIZE__; wm size; \
            echo __WMDENSITY__; wm density; \
            echo __ROT__; dumpsys window displays | grep -E 'mCurrentRotation|orientation='; \
            dumpsys input | grep -i orientation";
        let raw = self.shell_exec(serial, script).await?;
        let markers = ["__WMSIZE__", "__WMDENSITY__", "__ROT__"];
        let wmsize_raw = extract_section(&raw, "__WMSIZE__", &markers[1..]);
        let density_raw = extract_section(&raw, "__WMDENSITY__", &markers[2..]);
        let rot_raw = extract_section(&raw, "__ROT__", &[]);

        let (width, height) = parse_wm_size(wmsize_raw);
        let density = parse_wm_density(density_raw);
        let rotation = parse_rotation(rot_raw);

        Ok(DisplayGeometry {
            width,
            height,
            density,
            rotation,
        })
    }

    /// Lists installed Android applications (user apps, plus system apps when `include_system` is true).
    pub async fn list_packages(
        &self,
        serial: &str,
        include_system: bool,
    ) -> Result<Vec<AndroidAppInfo>> {
        let user_raw = self.shell_exec(serial, "pm list packages -f -3").await?;
        let user_pkgs = parse_pm_packages(&user_raw);

        let sys_pkgs = if include_system {
            let sys_raw = self.shell_exec(serial, "pm list packages -f -s").await?;
            parse_pm_packages(&sys_raw)
        } else {
            Vec::new()
        };

        let ver_raw = self
            .shell_exec(
                serial,
                "dumpsys package packages | grep -E 'Package \\[|versionName='",
            )
            .await
            .unwrap_or_default();
        let versions = parse_package_versions(&ver_raw);

        let mut apps = Vec::with_capacity(user_pkgs.len() + sys_pkgs.len());
        for (pkg, apk_path) in user_pkgs {
            let version_name = versions.get(&pkg).cloned();
            apps.push(AndroidAppInfo {
                package_name: pkg,
                is_system: false,
                version_name,
                apk_path,
            });
        }
        for (pkg, apk_path) in sys_pkgs {
            let version_name = versions.get(&pkg).cloned();
            apps.push(AndroidAppInfo {
                package_name: pkg,
                is_system: true,
                version_name,
                apk_path,
            });
        }

        apps.sort_by(|a, b| a.package_name.cmp(&b.package_name));
        Ok(apps)
    }

    /// Returns the set of disabled package names (`pm list packages -d`).
    pub async fn list_disabled_packages(&self, serial: &str) -> Result<HashSet<String>> {
        let raw = self.shell_exec(serial, "pm list packages -d").await?;
        Ok(parse_pm_packages(&raw)
            .into_iter()
            .map(|(pkg, _)| pkg)
            .collect())
    }

    /// Installs a local APK by pushing to `/data/local/tmp/` via `sync:` and running `pm install -r -t`.
    pub async fn install_apk(&self, serial: &str, apk_path: &Path) -> Result<()> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let remote_tmp = format!("/data/local/tmp/.escrcpy_install_{nanos}.apk");

        self.sync_push(
            serial,
            apk_path,
            &remote_tmp,
            0o100644,
            None,
            CancellationToken::new(),
        )
        .await?;

        let install_res = self
            .shell_exec(serial, &format!("pm install -r -t {}", shell_quote(&remote_tmp)))
            .await;
        let _ = self.sync_remove(serial, &remote_tmp, false).await;

        let out = install_res?;
        if out.contains("Success") {
            Ok(())
        } else {
            Err(AdbError::Protocol(format!(
                "pm install failed: {}",
                out.trim()
            )))
        }
    }

    /// Uninstalls a package (`pm uninstall <pkg>`).
    pub async fn uninstall_package(&self, serial: &str, pkg: &str) -> Result<()> {
        let out = self
            .shell_exec(serial, &format!("pm uninstall {}", shell_quote(pkg)))
            .await?;
        if out.contains("Success") {
            Ok(())
        } else {
            Err(AdbError::Protocol(format!(
                "pm uninstall {pkg} failed: {}",
                out.trim()
            )))
        }
    }

    /// Force-stops an application (`am force-stop <pkg>`).
    pub async fn force_stop_package(&self, serial: &str, pkg: &str) -> Result<()> {
        let cmd = format!("am force-stop {}", shell_quote(pkg));
        self.shell_checked(serial, &cmd).await
    }

    /// Extracts an installed package's APK (`pm path <pkg>` + `sync_pull`).
    pub async fn extract_apk(&self, serial: &str, pkg: &str, dest: &Path) -> Result<()> {
        let out = self
            .shell_exec(serial, &format!("pm path {}", shell_quote(pkg)))
            .await?;
        let remote_apk = parse_pm_path(&out).ok_or_else(|| {
            AdbError::Protocol(format!("could not resolve APK path for package '{pkg}'"))
        })?;
        self.sync_pull(serial, &remote_apk, dest, None, CancellationToken::new())
            .await?;
        Ok(())
    }
}
