use bytes::{BufMut, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::{Result, ScrcpyError};

/// Maximum UTF-8 byte length for a single `InjectText` control packet in `scrcpy-server` v5.0.1.
pub const INJECT_TEXT_MAX_LENGTH: usize = 300;
/// Maximum UTF-8 byte length for a `SetClipboard` control packet in `scrcpy-server` v5.0.1.
pub const SET_CLIPBOARD_MAX_LENGTH: usize = 262_130;

// Android MotionEvent actions
pub const AMOTION_EVENT_ACTION_DOWN: u8 = 0;
pub const AMOTION_EVENT_ACTION_UP: u8 = 1;
pub const AMOTION_EVENT_ACTION_MOVE: u8 = 2;
pub const AMOTION_EVENT_ACTION_CANCEL: u8 = 3;
pub const AMOTION_EVENT_ACTION_POINTER_DOWN: u8 = 5;
pub const AMOTION_EVENT_ACTION_POINTER_UP: u8 = 6;
pub const AMOTION_EVENT_ACTION_HOVER_MOVE: u8 = 7;

// Android KeyEvent actions
pub const AKEY_EVENT_ACTION_DOWN: u8 = 0;
pub const AKEY_EVENT_ACTION_UP: u8 = 1;

// scrcpy GetClipboard copy_key values
pub const COPY_KEY_NONE: u8 = 0;
pub const COPY_KEY_COPY: u8 = 1;
pub const COPY_KEY_CUT: u8 = 2;

/// Complete `scrcpy-server` v5.0.1 client -> server control messages (`0..=22`).
#[derive(Debug, Clone, PartialEq)]
pub enum ControlMessage {
    /// Type `0`: `u8(0) | u8(action) | i32(keycode) | i32(repeat) | i32(meta_state)` (`14B`).
    InjectKeycode {
        action: u8,
        keycode: i32,
        repeat: i32,
        meta_state: i32,
    },
    /// Type `1`: `u8(1) | u32(len) | [u8; len]` (UTF-8; chunked to `<= 300B` when sent).
    InjectText { text: String },
    /// Type `2`: `u8(2) | u8(action) | i64(pointer_id) | i32(x) | i32(y) | u16(screen_w) | u16(screen_h) | u16(pressure_u16) | i32(action_button) | i32(buttons)` (`32B`).
    InjectTouchEvent {
        action: u8,
        pointer_id: i64,
        x: i32,
        y: i32,
        screen_w: u16,
        screen_h: u16,
        pressure: f32,
        action_button: i32,
        buttons: i32,
    },
    /// Type `3`: `u8(3) | i32(x) | i32(y) | u16(screen_w) | u16(screen_h) | i16(h_fixed) | i16(v_fixed) | i32(buttons)` (`21B`).
    InjectScrollEvent {
        x: i32,
        y: i32,
        screen_w: u16,
        screen_h: u16,
        h_scroll: f32,
        v_scroll: f32,
        buttons: i32,
    },
    /// Type `4`: `u8(4) | u8(action)` (`2B`).
    BackOrScreenOn { action: u8 },
    /// Type `5`: `u8(5)` (`1B`).
    ExpandNotificationPanel,
    /// Type `6`: `u8(6)` (`1B`).
    ExpandSettingsPanel,
    /// Type `7`: `u8(7)` (`1B`).
    CollapsePanels,
    /// Type `8`: `u8(8) | u8(copy_key)` (`2B`).
    GetClipboard { copy_key: u8 },
    /// Type `9`: `u8(9) | u64(sequence) | u8(paste) | u32(len) | [u8; len]`.
    SetClipboard {
        sequence: u64,
        paste: bool,
        text: String,
    },
    /// Type `10`: `u8(10) | u8(on)` (`2B`).
    SetDisplayPower { on: bool },
    /// Type `11`: `u8(11)` (`1B`).
    RotateDevice,
    /// Type `12`: `u8(12) | u16(id) | u16(vendor_id) | u16(product_id) | u8(name_len) | [u8; name_len] | u16(desc_len) | [u8; desc_len]`.
    UhidCreate {
        id: u16,
        vendor_id: u16,
        product_id: u16,
        name: String,
        report_desc: Vec<u8>,
    },
    /// Type `13`: `u8(13) | u16(id) | u16(data_len) | [u8; data_len]`.
    UhidInput { id: u16, data: Vec<u8> },
    /// Type `14`: `u8(14) | u16(id)` (`3B`).
    UhidDestroy { id: u16 },
    /// Type `15`: `u8(15)` (`1B`).
    OpenHardKeyboardSettings,
    /// Type `16`: `u8(16) | u8(name_len) | [u8; name_len]`.
    StartApp { name: String },
    /// Type `17`: `u8(17)` (`1B`).
    ResetVideo,
    /// Type `18`: `u8(18) | u8(on)` (`2B`).
    CameraSetTorch { on: bool },
    /// Type `19`: `u8(19)` (`1B`).
    CameraZoomIn,
    /// Type `20`: `u8(20)` (`1B`).
    CameraZoomOut,
    /// Type `21`: `u8(21) | u16(width) | u16(height)` (`5B`).
    ResizeDisplay { width: u16, height: u16 },
    /// Type `22`: `u8(22) | u32(len) | [u8; len]`.
    ScanFile { path: String },
}

/// Complete `scrcpy-server` v5.0.1 server -> client device messages (`0..=2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceMessage {
    /// Type `0`: `u8(0) | u32(len) | [u8; len]`.
    Clipboard { text: String },
    /// Type `1`: `u8(1) | u64(sequence)`.
    AckClipboard { sequence: u64 },
    /// Type `2`: `u8(2) | u16(id) | u16(len) | [u8; len]`.
    UhidOutput { id: u16, data: Vec<u8> },
}

/// Converts normalized pressure `[0.0, 1.0]` to `scrcpy`'s unsigned 16-bit fixed point.
#[inline]
pub fn float_to_u16_fixed(pressure: f32) -> u16 {
    (pressure.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// Converts `scrcpy` scroll float (in `[-16.0, 16.0]`) to signed 16-bit fixed point.
#[inline]
pub fn float_to_i16_fixed(v: f32) -> i16 {
    let n = (v / 16.0).clamp(-1.0, 1.0);
    if n >= 1.0 {
        0x7fff
    } else {
        (n * 32768.0).round() as i16
    }
}

/// Splits UTF-8 text into slices each at most `max_bytes` bytes without breaking code points.
pub fn split_utf8_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
    if text.is_empty() || max_bytes == 0 {
        return if text.is_empty() {
            vec![""]
        } else {
            Vec::new()
        };
    }
    if text.len() <= max_bytes {
        return vec![text];
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < text.len() {
        let mut end = (start + max_bytes).min(text.len());
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            // Single character wider than max_bytes; advance one char to avoid infinite loop.
            end = text[start..]
                .char_indices()
                .nth(1)
                .map(|(idx, _)| start + idx)
                .unwrap_or(text.len());
        }
        chunks.push(&text[start..end]);
        start = end;
    }
    chunks
}

impl ControlMessage {
    /// Encodes a single `ControlMessage` into exact big-endian `scrcpy-server` v5.0.1 wire bytes.
    pub fn encode(&self) -> Result<Bytes> {
        let mut buf = BytesMut::new();
        match self {
            Self::InjectKeycode {
                action,
                keycode,
                repeat,
                meta_state,
            } => {
                buf.reserve(14);
                buf.put_u8(0);
                buf.put_u8(*action);
                buf.put_i32(*keycode);
                buf.put_i32(*repeat);
                buf.put_i32(*meta_state);
            }
            Self::InjectText { text } => {
                let len = u32::try_from(text.len()).map_err(|_| {
                    ScrcpyError::Protocol("InjectText payload exceeds u32 length".into())
                })?;
                buf.reserve(5 + text.len());
                buf.put_u8(1);
                buf.put_u32(len);
                buf.put_slice(text.as_bytes());
            }
            Self::InjectTouchEvent {
                action,
                pointer_id,
                x,
                y,
                screen_w,
                screen_h,
                pressure,
                action_button,
                buttons,
            } => {
                buf.reserve(32);
                buf.put_u8(2);
                buf.put_u8(*action);
                buf.put_i64(*pointer_id);
                buf.put_i32(*x);
                buf.put_i32(*y);
                buf.put_u16(*screen_w);
                buf.put_u16(*screen_h);
                buf.put_u16(float_to_u16_fixed(*pressure));
                buf.put_i32(*action_button);
                buf.put_i32(*buttons);
            }
            Self::InjectScrollEvent {
                x,
                y,
                screen_w,
                screen_h,
                h_scroll,
                v_scroll,
                buttons,
            } => {
                buf.reserve(21);
                buf.put_u8(3);
                buf.put_i32(*x);
                buf.put_i32(*y);
                buf.put_u16(*screen_w);
                buf.put_u16(*screen_h);
                buf.put_i16(float_to_i16_fixed(*h_scroll));
                buf.put_i16(float_to_i16_fixed(*v_scroll));
                buf.put_i32(*buttons);
            }
            Self::BackOrScreenOn { action } => {
                buf.reserve(2);
                buf.put_u8(4);
                buf.put_u8(*action);
            }
            Self::ExpandNotificationPanel => {
                buf.put_u8(5);
            }
            Self::ExpandSettingsPanel => {
                buf.put_u8(6);
            }
            Self::CollapsePanels => {
                buf.put_u8(7);
            }
            Self::GetClipboard { copy_key } => {
                buf.reserve(2);
                buf.put_u8(8);
                buf.put_u8(*copy_key);
            }
            Self::SetClipboard {
                sequence,
                paste,
                text,
            } => {
                if text.len() > SET_CLIPBOARD_MAX_LENGTH {
                    return Err(ScrcpyError::Protocol(format!(
                        "SetClipboard payload ({} bytes) exceeds max {SET_CLIPBOARD_MAX_LENGTH} bytes",
                        text.len()
                    )));
                }
                buf.reserve(14 + text.len());
                buf.put_u8(9);
                buf.put_u64(*sequence);
                buf.put_u8(u8::from(*paste));
                buf.put_u32(text.len() as u32);
                buf.put_slice(text.as_bytes());
            }
            Self::SetDisplayPower { on } => {
                buf.reserve(2);
                buf.put_u8(10);
                buf.put_u8(u8::from(*on));
            }
            Self::RotateDevice => {
                buf.put_u8(11);
            }
            Self::UhidCreate {
                id,
                vendor_id,
                product_id,
                name,
                report_desc,
            } => {
                let name_len = u8::try_from(name.len()).map_err(|_| {
                    ScrcpyError::Protocol(format!(
                        "UhidCreate name ({} bytes) exceeds 255 bytes",
                        name.len()
                    ))
                })?;
                let desc_len = u16::try_from(report_desc.len()).map_err(|_| {
                    ScrcpyError::Protocol(format!(
                        "UhidCreate report_desc ({} bytes) exceeds 65535 bytes",
                        report_desc.len()
                    ))
                })?;
                buf.reserve(10 + name.len() + report_desc.len());
                buf.put_u8(12);
                buf.put_u16(*id);
                buf.put_u16(*vendor_id);
                buf.put_u16(*product_id);
                buf.put_u8(name_len);
                buf.put_slice(name.as_bytes());
                buf.put_u16(desc_len);
                buf.put_slice(report_desc);
            }
            Self::UhidInput { id, data } => {
                let data_len = u16::try_from(data.len()).map_err(|_| {
                    ScrcpyError::Protocol(format!(
                        "UhidInput data ({} bytes) exceeds 65535 bytes",
                        data.len()
                    ))
                })?;
                buf.reserve(5 + data.len());
                buf.put_u8(13);
                buf.put_u16(*id);
                buf.put_u16(data_len);
                buf.put_slice(data);
            }
            Self::UhidDestroy { id } => {
                buf.reserve(3);
                buf.put_u8(14);
                buf.put_u16(*id);
            }
            Self::OpenHardKeyboardSettings => {
                buf.put_u8(15);
            }
            Self::StartApp { name } => {
                let name_len = u8::try_from(name.len()).map_err(|_| {
                    ScrcpyError::Protocol(format!(
                        "StartApp name ({} bytes) exceeds 255 bytes",
                        name.len()
                    ))
                })?;
                buf.reserve(2 + name.len());
                buf.put_u8(16);
                buf.put_u8(name_len);
                buf.put_slice(name.as_bytes());
            }
            Self::ResetVideo => {
                buf.put_u8(17);
            }
            Self::CameraSetTorch { on } => {
                buf.reserve(2);
                buf.put_u8(18);
                buf.put_u8(u8::from(*on));
            }
            Self::CameraZoomIn => {
                buf.put_u8(19);
            }
            Self::CameraZoomOut => {
                buf.put_u8(20);
            }
            Self::ResizeDisplay { width, height } => {
                buf.reserve(5);
                buf.put_u8(21);
                buf.put_u16(*width);
                buf.put_u16(*height);
            }
            Self::ScanFile { path } => {
                let len = u32::try_from(path.len()).map_err(|_| {
                    ScrcpyError::Protocol("ScanFile path exceeds u32 length".into())
                })?;
                buf.reserve(5 + path.len());
                buf.put_u8(22);
                buf.put_u32(len);
                buf.put_slice(path.as_bytes());
            }
        }
        Ok(buf.freeze())
    }

    /// Encodes a `ControlMessage` into one or more wire packets, splitting `InjectText`
    /// payloads exceeding 300 bytes along UTF-8 character boundaries.
    pub fn encode_packets(&self) -> Result<Vec<Bytes>> {
        if let Self::InjectText { text } = self
            && text.len() > INJECT_TEXT_MAX_LENGTH
        {
            let chunks = split_utf8_chunks(text, INJECT_TEXT_MAX_LENGTH);
            let mut packets = Vec::with_capacity(chunks.len());
            for chunk in chunks {
                packets.push(
                    Self::InjectText {
                        text: chunk.to_string(),
                    }
                    .encode()?,
                );
            }
            return Ok(packets);
        }
        Ok(vec![self.encode()?])
    }
}

impl DeviceMessage {
    /// Encodes a `DeviceMessage` (primarily for mock server testing).
    pub fn encode(&self) -> Result<Bytes> {
        let mut buf = BytesMut::new();
        match self {
            Self::Clipboard { text } => {
                let len = u32::try_from(text.len()).map_err(|_| {
                    ScrcpyError::Protocol("Clipboard text exceeds u32 length".into())
                })?;
                buf.reserve(5 + text.len());
                buf.put_u8(0);
                buf.put_u32(len);
                buf.put_slice(text.as_bytes());
            }
            Self::AckClipboard { sequence } => {
                buf.reserve(9);
                buf.put_u8(1);
                buf.put_u64(*sequence);
            }
            Self::UhidOutput { id, data } => {
                let len = u16::try_from(data.len()).map_err(|_| {
                    ScrcpyError::Protocol("UhidOutput data exceeds u16 length".into())
                })?;
                buf.reserve(5 + data.len());
                buf.put_u8(2);
                buf.put_u16(*id);
                buf.put_u16(len);
                buf.put_slice(data);
            }
        }
        Ok(buf.freeze())
    }

    /// Decodes a complete `DeviceMessage` from an exact byte slice.
    pub fn decode(bytes: &[u8]) -> Result<(Self, usize)> {
        if bytes.is_empty() {
            return Err(ScrcpyError::Protocol("empty DeviceMessage buffer".into()));
        }
        match bytes[0] {
            0 => {
                if bytes.len() < 5 {
                    return Err(ScrcpyError::Protocol("truncated Clipboard header".into()));
                }
                let len = u32::from_be_bytes(bytes[1..5].try_into().unwrap()) as usize;
                let end = 5 + len;
                if bytes.len() < end {
                    return Err(ScrcpyError::Protocol("truncated Clipboard payload".into()));
                }
                let text = String::from_utf8_lossy(&bytes[5..end]).into_owned();
                Ok((Self::Clipboard { text }, end))
            }
            1 => {
                if bytes.len() < 9 {
                    return Err(ScrcpyError::Protocol("truncated AckClipboard".into()));
                }
                let sequence = u64::from_be_bytes(bytes[1..9].try_into().unwrap());
                Ok((Self::AckClipboard { sequence }, 9))
            }
            2 => {
                if bytes.len() < 5 {
                    return Err(ScrcpyError::Protocol("truncated UhidOutput header".into()));
                }
                let id = u16::from_be_bytes(bytes[1..3].try_into().unwrap());
                let len = u16::from_be_bytes(bytes[3..5].try_into().unwrap()) as usize;
                let end = 5 + len;
                if bytes.len() < end {
                    return Err(ScrcpyError::Protocol("truncated UhidOutput payload".into()));
                }
                let data = bytes[5..end].to_vec();
                Ok((Self::UhidOutput { id, data }, end))
            }
            other => Err(ScrcpyError::Protocol(format!(
                "unknown DeviceMessage type {other}"
            ))),
        }
    }

    /// Reads the next `DeviceMessage` from an async stream, returning `Ok(None)` on clean EOF.
    pub async fn read_from<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Self>> {
        let mut msg_type = [0u8; 1];
        match reader.read_exact(&mut msg_type).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(e) => return Err(ScrcpyError::Io(e)),
        }

        match msg_type[0] {
            0 => {
                let len = reader.read_u32().await? as usize;
                if len > SET_CLIPBOARD_MAX_LENGTH * 2 {
                    return Err(ScrcpyError::Protocol(format!(
                        "DeviceMessage Clipboard length {len} exceeds limit"
                    )));
                }
                let mut payload = vec![0u8; len];
                if len > 0 {
                    reader.read_exact(&mut payload).await?;
                }
                let text = String::from_utf8_lossy(&payload).into_owned();
                Ok(Some(Self::Clipboard { text }))
            }
            1 => {
                let sequence = reader.read_u64().await?;
                Ok(Some(Self::AckClipboard { sequence }))
            }
            2 => {
                let id = reader.read_u16().await?;
                let len = reader.read_u16().await? as usize;
                let mut data = vec![0u8; len];
                if len > 0 {
                    reader.read_exact(&mut data).await?;
                }
                Ok(Some(Self::UhidOutput { id, data }))
            }
            other => Err(ScrcpyError::Protocol(format!(
                "unknown DeviceMessage type {other}"
            ))),
        }
    }
}
