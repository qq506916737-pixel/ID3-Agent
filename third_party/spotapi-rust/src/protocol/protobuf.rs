//! Minimal zero-dependency Protobuf wire-format encoder & decoder for Canvas and Profile APIs.

use crate::errors::{Result, SpotApiError};
use std::collections::HashMap;

/// Encode an unsigned 64-bit integer as Protobuf base-128 varint.
pub fn encode_varint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
            out.push(byte);
        } else {
            out.push(byte);
            break;
        }
    }
}

/// Encode a length-delimited Protobuf field (wire type 2) containing raw bytes.
pub fn encode_field_bytes(field_number: u32, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    encode_varint(((field_number as u64) << 3) | 2, &mut out);
    encode_varint(payload.len() as u64, &mut out);
    out.extend_from_slice(payload);
    out
}

/// Encode a length-delimited Protobuf UTF-8 string field (wire type 2).
pub fn encode_field_str(field_number: u32, value: &str) -> Vec<u8> {
    encode_field_bytes(field_number, value.as_bytes())
}

/// Encode a varint Protobuf field (wire type 0).
pub fn encode_field_varint(field_number: u32, value: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    encode_varint((field_number as u64) << 3, &mut out);
    encode_varint(value, &mut out);
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtoValue {
    Varint(u64),
    Fixed64(u64),
    Fixed32(u32),
    Bytes(Vec<u8>),
}

/// Decoded wire-level Protobuf message keyed by field number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtoMessage {
    fields: HashMap<u32, Vec<ProtoValue>>,
}

fn read_varint(data: &[u8], pos: &mut usize) -> Result<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        if *pos >= data.len() {
            return Err(SpotApiError::base("Truncated protobuf varint"));
        }
        let b = data[*pos];
        *pos += 1;
        if shift >= 64 {
            return Err(SpotApiError::base("Protobuf varint overflow"));
        }
        result |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
}

impl ProtoMessage {
    pub fn decode(data: &[u8]) -> Result<Self> {
        let mut fields: HashMap<u32, Vec<ProtoValue>> = HashMap::new();
        let mut pos = 0usize;
        while pos < data.len() {
            let tag = read_varint(data, &mut pos)?;
            let field_num = (tag >> 3) as u32;
            let wire_type = (tag & 0x07) as u8;
            if field_num == 0 {
                return Err(SpotApiError::base("Invalid protobuf field number 0"));
            }
            let val = match wire_type {
                0 => ProtoValue::Varint(read_varint(data, &mut pos)?),
                1 => {
                    if pos + 8 > data.len() {
                        return Err(SpotApiError::base("Truncated protobuf fixed64"));
                    }
                    let mut buf = [0u8; 8];
                    buf.copy_from_slice(&data[pos..pos + 8]);
                    pos += 8;
                    ProtoValue::Fixed64(u64::from_le_bytes(buf))
                }
                2 => {
                    let len = read_varint(data, &mut pos)? as usize;
                    if pos.saturating_add(len) > data.len() {
                        return Err(SpotApiError::base("Truncated protobuf length-delimited field"));
                    }
                    let slice = data[pos..pos + len].to_vec();
                    pos += len;
                    ProtoValue::Bytes(slice)
                }
                5 => {
                    if pos + 4 > data.len() {
                        return Err(SpotApiError::base("Truncated protobuf fixed32"));
                    }
                    let mut buf = [0u8; 4];
                    buf.copy_from_slice(&data[pos..pos + 4]);
                    pos += 4;
                    ProtoValue::Fixed32(u32::from_le_bytes(buf))
                }
                other => {
                    return Err(SpotApiError::base(format!(
                        "Unsupported protobuf wire type: {other}"
                    )));
                }
            };
            fields.entry(field_num).or_default().push(val);
        }
        Ok(Self { fields })
    }

    pub fn string(&self, field: u32) -> String {
        self.fields
            .get(&field)
            .and_then(|vals| {
                vals.iter().find_map(|v| match v {
                    ProtoValue::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
                    _ => None,
                })
            })
            .unwrap_or_default()
    }

    pub fn integer(&self, field: u32) -> Option<i64> {
        self.fields.get(&field).and_then(|vals| {
            vals.iter().find_map(|v| match v {
                ProtoValue::Varint(n) => Some(*n as i64),
                ProtoValue::Fixed64(n) => Some(*n as i64),
                ProtoValue::Fixed32(n) => Some(*n as i64),
                _ => None,
            })
        })
    }

    pub fn bytes(&self, field: u32) -> Option<&[u8]> {
        self.fields.get(&field).and_then(|vals| {
            vals.iter().find_map(|v| match v {
                ProtoValue::Bytes(b) => Some(b.as_slice()),
                _ => None,
            })
        })
    }

    pub fn messages(&self, field: u32) -> Vec<ProtoMessage> {
        self.fields
            .get(&field)
            .map(|vals| {
                vals.iter()
                    .filter_map(|v| match v {
                        ProtoValue::Bytes(b) => ProtoMessage::decode(b).ok(),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}
