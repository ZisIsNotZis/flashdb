//! Memcomparable logical sort positions and bounded union top-K lookup.
use super::btree::upper;
use crate::adaptive::query_keys;
use crate::query::{CandidateRows, Find};
use redb::ReadableTable;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;
use std::ops::Bound;
fn error(message: impl std::fmt::Display) -> io::Error {
    io::Error::other(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn encoded_compound_positions_preserve_scalar_order_extrema_and_text_prefixes() {
        let values = vec![
            Value::Null,
            json!(false),
            json!(true),
            json!(i64::MIN),
            json!(-1),
            json!(0),
            json!(i64::MAX),
            json!(u64::MAX),
            json!(""),
            json!("a"),
            json!("a\0"),
            json!("a\0z"),
            json!("a\u{1}"),
            json!("aa"),
            json!("b"),
            json!("汉"),
            json!("😀"),
        ];
        let mut previous = None;
        for left in &values {
            for right in &values {
                let mut key = Vec::new();
                append_values(&mut key, [left.clone(), right.clone()]).unwrap();
                if let Some(previous) = &previous {
                    assert!(previous < &key, "{left:?}, {right:?}");
                }
                previous = Some(key);
            }
        }
    }
}

pub(super) fn append_values(
    key: &mut Vec<u8>,
    values: impl IntoIterator<Item = Value>,
) -> io::Result<()> {
    for value in values {
        match value {
            Value::Null => key.push(0),
            Value::Bool(value) => {
                key.push(1);
                key.push(u8::from(value));
            }
            Value::Number(value) => {
                let value = value
                    .as_i64()
                    .map(i128::from)
                    .or_else(|| value.as_u64().map(i128::from))
                    .ok_or_else(|| error("non-integer ordered key"))?;
                key.push(2);
                key.extend_from_slice(&((value as u128) ^ (1u128 << 127)).to_be_bytes());
            }
            Value::String(value) => {
                key.push(3);
                for byte in value.bytes() {
                    key.push(byte);
                    if byte == 0 {
                        key.push(255);
                    }
                }
                key.extend_from_slice(&[0, 0]);
            }
            _ => return Err(error("non-scalar ordered key")),
        }
    }
    Ok(())
}

pub(super) fn lookup(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    id: u64,
    fields: &[String],
    covering: bool,
    find: &Find,
    params: &BTreeMap<String, Value>,
    blocks: &BTreeMap<String, Vec<Value>>,
) -> io::Result<Option<CandidateRows>> {
    let after = find.page_cursor(params)?;
    let mut queries = BTreeMap::new();
    let mut query_bytes = 0usize;
    for values in query_keys(find, params, blocks, fields)? {
        let encoded = serde_json::to_vec(&values).map_err(error)?;
        if !queries.contains_key(&encoded) {
            query_bytes = query_bytes.saturating_add(encoded.len() + 128);
            if query_bytes > 8 * 1024 * 1024 {
                return Ok(None);
            }
            queries.insert(encoded, values);
        }
    }
    // A per-key top-(K+1) contains the union's global top-(K+1). Keep one
    // bounded global frontier; many parent keys cannot multiply retained rows.
    let limit = find.limit + 1;
    let mut top: BTreeMap<Vec<u8>, (u64, Vec<u8>)> = BTreeMap::new();
    let mut charged = 0usize;
    for (encoded, values) in queries {
        let mut prefix = id.to_be_bytes().to_vec();
        prefix.extend_from_slice(&Sha256::digest(&encoded));
        let end = upper(&prefix);
        let mut start = prefix.clone();
        let exclusive = if let Some(after) = &after {
            append_values(&mut start, after.values.iter().cloned())?;
            start.extend_from_slice(&after.reference.to_be_bytes());
            true
        } else {
            false
        };
        let start = if exclusive {
            Bound::Excluded(start.as_slice())
        } else {
            Bound::Included(start.as_slice())
        };
        for entry in table
            .range::<&[u8]>((start, Bound::Excluded(end.as_slice())))
            .map_err(error)?
        {
            let (key, value) = entry.map_err(error)?;
            let key = key.value();
            if key.len() < 49 {
                return Err(error("invalid ordered projection key"));
            }
            let position = &key[40..];
            if top.len() == limit
                && top
                    .last_key_value()
                    .is_some_and(|(last, _)| position >= last.as_slice())
            {
                break;
            }
            if top.contains_key(position) {
                continue;
            }
            // Hash collisions must not consume the bounded frontier or hide a
            // real match. Predicate/join columns always belong to the projection.
            if !fields.is_empty() {
                let row: Map<String, Value> =
                    serde_json::from_slice(value.value()).map_err(error)?;
                let mut matches = true;
                for (field, expected) in fields.iter().zip(&values) {
                    let actual = row
                        .get(field)
                        .ok_or_else(|| error("projection is missing an association field"))?;
                    matches &= actual == expected;
                }
                if !matches {
                    continue;
                }
            }
            if top.len() == limit {
                let (key, (_, doc)) = top.pop_last().unwrap();
                charged = charged.saturating_sub(128 + key.len() + doc.len());
            }
            let handle = u64::from_be_bytes(key[key.len() - 8..].try_into().unwrap());
            let doc = if covering {
                value.value().to_vec()
            } else {
                Vec::new()
            };
            charged = charged.saturating_add(128 + position.len() + doc.len());
            if charged > 8 * 1024 * 1024 {
                return Ok(None);
            }
            top.insert(position.to_vec(), (handle, doc));
        }
    }
    let mut handles = Vec::with_capacity(top.len());
    let mut documents = BTreeMap::new();
    for (_, (handle, doc)) in top {
        handles.push(handle);
        if covering {
            documents.insert(handle, doc);
        }
    }
    Ok(Some(CandidateRows {
        handles,
        documents,
        access_path: if covering {
            "learned_covering"
        } else {
            "learned_disk_secondary"
        },
    }))
}
