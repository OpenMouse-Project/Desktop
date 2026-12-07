use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const OMK1_PREFIX: &str = "OMK1:";

const MAX_PAYLOAD_SIZE: usize = 65_536; // 64 KiB

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Omk1Payload {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(default)]
    pub values: BTreeMap<String, serde_json::Value>,
}

fn default_version() -> u32 {
    1
}

impl Default for Omk1Payload {
    fn default() -> Self {
        Self {
            version: 1,
            device_name: None,
            device_key: None,
            game: None,
            values: BTreeMap::new(),
        }
    }
}

pub fn encode_omk1(payload: &Omk1Payload) -> Result<String, String> {
    let json_bytes = serde_json::to_vec(payload)
        .map_err(|e| format!("Failed to serialize OMK1Payload to JSON: {}", e))?;

    if json_bytes.len() > MAX_PAYLOAD_SIZE {
        return Err(format!(
            "Payload size {} exceeds maximum allowed size of {} bytes",
            json_bytes.len(),
            MAX_PAYLOAD_SIZE
        ));
    }

    let encoded_b64 = base64_encode(&json_bytes);
    Ok(format!("{}{}", OMK1_PREFIX, encoded_b64))
}

pub fn decode_omk1(input: &str) -> Result<Omk1Payload, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Input string is empty".to_string());
    }

    if !trimmed.starts_with(OMK1_PREFIX) {
        return Err(format!("Input does not start with expected prefix '{}'", OMK1_PREFIX));
    }

    let b64_part = &trimmed[OMK1_PREFIX.len()..];
    if b64_part.is_empty() {
        return Err("Missing base64 payload after prefix".to_string());
    }

    let decoded_bytes = base64_decode(b64_part)?;

    if decoded_bytes.len() > MAX_PAYLOAD_SIZE {
        return Err(format!(
            "Decoded payload size {} exceeds maximum allowed size of {} bytes",
            decoded_bytes.len(),
            MAX_PAYLOAD_SIZE
        ));
    }

    let payload: Omk1Payload = serde_json::from_slice(&decoded_bytes)
        .map_err(|e| format!("Failed to parse JSON from decoded OMK1 payload: {}", e))?;

    if payload.version == 0 {
        return Err("Invalid OMK1 version: 0 is not supported".to_string());
    }
    if payload.version > 10 {
        return Err(format!(
            "Unsupported OMK1 version {}: maximum supported version is 10",
            payload.version
        ));
    }

    Ok(payload)
}

pub fn from_game_profile(
    game: Option<&str>,
    device_key: Option<&str>,
    device_name: Option<&str>,
    profile: &crate::GameProfile,
) -> Omk1Payload {
    Omk1Payload {
        version: 1,
        device_name: device_name.map(|s| s.to_string()),
        device_key: device_key.map(|s| s.to_string()),
        game: game.map(|s| s.to_string()),
        values: profile.values.clone(),
    }
}

impl Omk1Payload {
    pub fn to_game_profile(&self) -> crate::GameProfile {
        crate::GameProfile {
            values: self.values.clone(),
            auto_apply: false,
        }
    }
}

// Standard RFC 4648 base64 implementation without external crates
const BASE64_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(input: &[u8]) -> String {
    let mut result = String::with_capacity(input.len().div_ceil(3) * 4);
    let chunks = input.chunks(3);
    for chunk in chunks {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };

        let i0 = b0 >> 2;
        let i1 = ((b0 & 0x03) << 4) | (b1 >> 4);
        let i2 = ((b1 & 0x0f) << 2) | (b2 >> 6);
        let i3 = b2 & 0x3f;

        result.push(BASE64_CHARS[i0] as char);
        result.push(BASE64_CHARS[i1] as char);
        if chunk.len() > 1 {
            result.push(BASE64_CHARS[i2] as char);
        } else {
            result.push('=');
        }
        if chunk.len() > 2 {
            result.push(BASE64_CHARS[i3] as char);
        } else {
            result.push('=');
        }
    }
    result
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err("Invalid base64 length: must be a multiple of 4".to_string());
    }

    let mut lookup = [255u8; 256];
    for (i, &c) in BASE64_CHARS.iter().enumerate() {
        lookup[c as usize] = i as u8;
    }

    let mut output = Vec::with_capacity((bytes.len() / 4) * 3);
    let chunks = bytes.chunks(4);
    let total_chunks = chunks.len();

    for (chunk_idx, chunk) in chunks.enumerate() {
        let is_last = chunk_idx + 1 == total_chunks;
        let mut vals = [0u8; 4];
        let mut padding_count = 0;

        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                if !is_last || i < 2 {
                    return Err(format!("Unexpected padding character '=' at index {}", i));
                }
                padding_count += 1;
                vals[i] = 0;
            } else {
                if padding_count > 0 {
                    return Err("Non-padding character found after padding '='".to_string());
                }
                let val = lookup[c as usize];
                if val == 255 {
                    return Err(format!("Invalid base64 character '{}' found", c as char));
                }
                vals[i] = val;
            }
        }

        if padding_count > 2 {
            return Err("Too many padding characters".to_string());
        }

        let b0 = (vals[0] << 2) | (vals[1] >> 4);
        let b1 = ((vals[1] & 0x0f) << 4) | (vals[2] >> 2);
        let b2 = ((vals[2] & 0x03) << 6) | vals[3];

        output.push(b0);
        if padding_count < 2 {
            output.push(b1);
        }
        if padding_count < 1 {
            output.push(b2);
        }
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_round_trip_basic() {
        let mut payload = Omk1Payload {
            game: Some("Cyberpunk 2077".to_string()),
            device_name: Some("OpenMouse Pro".to_string()),
            ..Default::default()
        };
        payload.values.insert("dpi".to_string(), serde_json::json!(1600));

        let encoded = encode_omk1(&payload).unwrap();
        assert!(encoded.starts_with(OMK1_PREFIX));

        let decoded = decode_omk1(&encoded).unwrap();
        assert_eq!(decoded, payload);
    }

    #[test]
    fn test_unicode_and_complex_json() {
        let mut payload = Omk1Payload {
            game: Some("🎮 Test Game 🚀".to_string()),
            ..Default::default()
        };
        payload.values.insert("nested".to_string(), serde_json::json!({
            "array": [1, 2, "three"],
            "bool": true,
            "float": 2.75
        }));

        let encoded = encode_omk1(&payload).unwrap();
        let decoded = decode_omk1(&encoded).unwrap();
        assert_eq!(decoded, payload);
    }

    #[test]
    fn test_whitespace_trimming() {
        let payload = Omk1Payload::default();
        let encoded = encode_omk1(&payload).unwrap();
        let padded = format!("  \n\t {} \r\n ", encoded);

        let decoded = decode_omk1(&padded).unwrap();
        assert_eq!(decoded, payload);
    }

    #[test]
    fn test_missing_prefix_error() {
        let payload = Omk1Payload::default();
        let encoded = encode_omk1(&payload).unwrap();
        // strip prefix
        let invalid = &encoded[OMK1_PREFIX.len()..];

        let res = decode_omk1(invalid);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("does not start with expected prefix"));
    }

    #[test]
    fn test_invalid_base64_error() {
        let invalid = "OMK1:@@@@INVALID_B64!!!!";
        let res = decode_omk1(invalid);
        assert!(res.is_err());
    }

    #[test]
    fn test_invalid_json_error() {
        // Valid base64 encoding of non-JSON text "not json"
        let b64 = base64_encode(b"not json");
        let input = format!("{}{}", OMK1_PREFIX, b64);
        let res = decode_omk1(&input);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Failed to parse JSON"));
    }

    #[test]
    fn test_version_zero_rejection() {
        let payload = Omk1Payload {
            version: 0,
            ..Default::default()
        };
        let encoded = encode_omk1(&payload).unwrap();
        let res = decode_omk1(&encoded);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("version: 0"));
    }

    #[test]
    fn test_empty_input_rejection() {
        assert!(decode_omk1("").is_err());
        assert!(decode_omk1("   ").is_err());
    }

    #[test]
    fn test_game_profile_conversion() {
        let profile = crate::GameProfile::default();
        let payload = from_game_profile(Some("Apex"), Some("dev1"), Some("Mouse"), &profile);
        assert_eq!(payload.game.as_deref(), Some("Apex"));
        let back = payload.to_game_profile();
        assert_eq!(back, profile);
    }
}
