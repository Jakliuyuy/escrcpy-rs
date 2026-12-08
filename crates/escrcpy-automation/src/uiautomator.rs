use escrcpy_adb::AdbClient;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use serde::{Deserialize, Serialize};

use crate::{AutomationError, Result};

pub const UIAUTOMATOR_TMP_PATH: &str = "/data/local/tmp/.escrcpy_ui.xml";
pub const UIAUTOMATOR_SDCARD_FALLBACK_PATH: &str = "/sdcard/.escrcpy_ui.xml";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct UiSelector {
    pub text: Option<String>,
    pub text_contains: Option<String>,
    pub resource_id: Option<String>,
    pub class_name: Option<String>,
    pub content_desc: Option<String>,
    pub index: Option<usize>,
}

impl UiSelector {
    pub fn matches(&self, node: &UiNode) -> bool {
        if let Some(ref text) = self.text
            && &node.text != text
        {
            return false;
        }
        if let Some(ref sub) = self.text_contains
            && !node.text.contains(sub.as_str())
        {
            return false;
        }
        if let Some(ref id) = self.resource_id
            && &node.resource_id != id
        {
            return false;
        }
        if let Some(ref cls) = self.class_name
            && &node.class_name != cls
        {
            return false;
        }
        if let Some(ref desc) = self.content_desc
            && &node.content_desc != desc
        {
            return false;
        }
        true
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UiNode {
    pub text: String,
    pub resource_id: String,
    pub class_name: String,
    pub content_desc: String,
    pub bounds: (i32, i32, i32, i32), // left, top, right, bottom
}

impl UiNode {
    /// Returns the center `(cx, cy)` of the node's bounding box.
    pub fn center(&self) -> (i32, i32) {
        let (left, top, right, bottom) = self.bounds;
        ((left + right) / 2, (top + bottom) / 2)
    }
}

/// Parses Android `uiautomator` bounds strings of the form `"[x1,y1][x2,y2]"`.
pub fn parse_bounds(raw: &str) -> Option<(i32, i32, i32, i32)> {
    let s = raw.trim();
    let rest = s.strip_prefix('[')?;
    let (first, second) = rest.split_once("][")?;
    let second = second.strip_suffix(']')?;
    let (x1, y1) = first.split_once(',')?;
    let (x2, y2) = second.split_once(',')?;
    let left = x1.trim().parse::<i32>().ok()?;
    let top = y1.trim().parse::<i32>().ok()?;
    let right = x2.trim().parse::<i32>().ok()?;
    let bottom = y2.trim().parse::<i32>().ok()?;
    Some((left, top, right, bottom))
}

/// Parses an `uiautomator` XML hierarchy dump into a flat list of [`UiNode`]s in document order.
pub fn parse_ui_hierarchy(xml: &str) -> Result<Vec<UiNode>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut nodes = Vec::new();
    let mut saw_hierarchy = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = e.name();
                if name.as_ref() == "hierarchy" {
                    saw_hierarchy = true;
                    continue;
                }
                if name.as_ref() != "node" {
                    continue;
                }

                let mut text = String::new();
                let mut resource_id = String::new();
                let mut class_name = String::new();
                let mut content_desc = String::new();
                let mut bounds = (0, 0, 0, 0);

                for attr_res in e.attributes() {
                    let attr = attr_res.map_err(|err| AutomationError::Xml(err.to_string()))?;
                    let key = attr.key.as_ref();
                    if !matches!(
                        key,
                        "text" | "resource-id" | "class" | "content-desc" | "bounds"
                    ) {
                        continue;
                    }
                    let val = attr
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(|err| AutomationError::Xml(err.to_string()))?;
                    match key {
                        "text" => text = val.into_owned(),
                        "resource-id" => resource_id = val.into_owned(),
                        "class" => class_name = val.into_owned(),
                        "content-desc" => content_desc = val.into_owned(),
                        "bounds" => {
                            if let Some(b) = parse_bounds(&val) {
                                bounds = b;
                            }
                        }
                        _ => {}
                    }
                }

                nodes.push(UiNode {
                    text,
                    resource_id,
                    class_name,
                    content_desc,
                    bounds,
                });
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(AutomationError::Xml(err.to_string())),
            _ => {}
        }
    }

    if !saw_hierarchy && nodes.is_empty() {
        return Err(AutomationError::Xml(
            "XML document does not contain a <hierarchy> or <node> element".to_string(),
        ));
    }

    Ok(nodes)
}

/// Returns all [`UiNode`]s matching `selector`.
pub fn find_matching_nodes(nodes: &[UiNode], selector: &UiSelector) -> Vec<UiNode> {
    nodes
        .iter()
        .filter(|n| selector.matches(n))
        .cloned()
        .collect()
}

/// Returns the matching [`UiNode`] selected by `selector.index.unwrap_or(0)`.
pub fn select_node(nodes: &[UiNode], selector: &UiSelector) -> Option<UiNode> {
    let idx = selector.index.unwrap_or(0);
    nodes.iter().filter(|n| selector.matches(n)).nth(idx).cloned()
}

/// Dumps the live Android UI hierarchy XML from `serial`.
///
/// Uses `/data/local/tmp/.escrcpy_ui.xml` first and removes the temporary XML immediately
/// after reading. Falls back to `/sdcard/.escrcpy_ui.xml` if `/data/local/tmp` is restricted.
pub async fn dump_ui_hierarchy(adb: &AdbClient, serial: &str) -> Result<String> {
    match dump_from_path(adb, serial, UIAUTOMATOR_TMP_PATH).await {
        Ok(xml) => Ok(xml),
        Err(first_err) => match dump_from_path(adb, serial, UIAUTOMATOR_SDCARD_FALLBACK_PATH).await {
            Ok(xml) => Ok(xml),
            Err(fallback_err) => Err(AutomationError::Xml(format!(
                "uiautomator dump failed on {UIAUTOMATOR_TMP_PATH} ({first_err}) and fallback {UIAUTOMATOR_SDCARD_FALLBACK_PATH} ({fallback_err})"
            ))),
        },
    }
}

async fn dump_from_path(adb: &AdbClient, serial: &str, remote_path: &str) -> Result<String> {
    let dump_out = adb
        .shell_exec(serial, &format!("uiautomator dump {remote_path}"))
        .await?;

    let read_res = adb.shell_bytes(serial, &format!("cat {remote_path}")).await;
    // Always remove the temporary XML file immediately after reading.
    let _ = adb.shell_exec(serial, &format!("rm -f {remote_path}")).await;

    let bytes = read_res?;
    let xml = String::from_utf8_lossy(&bytes).into_owned();
    if !xml.contains("<hierarchy") && !xml.contains("<node") {
        let msg = if dump_out.trim().is_empty() {
            "empty uiautomator XML output".to_string()
        } else {
            format!("uiautomator did not produce valid XML: {}", dump_out.trim())
        };
        return Err(AutomationError::Xml(msg));
    }

    Ok(xml)
}

/// Dumps the live UI hierarchy on `serial`, parses it, and finds the matching [`UiNode`].
pub async fn find_ui_node(
    adb: &AdbClient,
    serial: &str,
    selector: &UiSelector,
) -> Result<Option<UiNode>> {
    let xml = dump_ui_hierarchy(adb, serial).await?;
    let nodes = parse_ui_hierarchy(&xml)?;
    Ok(select_node(&nodes, selector))
}
