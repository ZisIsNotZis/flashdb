//! Conservative logical working-set accounting and bounded JSON serialization.
//! These charges are not allocator or RSS measurements.
use serde::Serialize;
use serde_json::{Map, Value};
use std::io::{self, Write};
pub(crate) const WORKING_BYTES: usize = 32 * 1024 * 1024;
const SOURCE_BYTES: usize = 65_536;
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub(crate) fn encoded_size<T: Serialize + ?Sized>(
    value: &T,
    limit: usize,
    message: &str,
) -> io::Result<usize> {
    struct Counter {
        bytes: usize,
        limit: usize,
    }
    impl Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit.saturating_sub(self.bytes) {
                return Err(invalid("encoded JSON limit"));
            }
            self.bytes += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter { bytes: 0, limit };
    serde_json::to_writer(&mut counter, value).map_err(|_| invalid(message))?;
    Ok(counter.bytes)
}

fn consume(total: &mut usize, bytes: usize) -> io::Result<()> {
    *total = total
        .checked_add(bytes)
        .ok_or_else(|| invalid("JSON source budget exceeded"))?;
    if *total > SOURCE_BYTES {
        return Err(invalid("JSON source exceeds 64 KiB"));
    }
    Ok(())
}
fn walk(value: &Value, depth: usize, total: &mut usize) -> io::Result<()> {
    match value {
        Value::Array(values) => {
            // serde_json's pinned reader decrements its 128 counter before
            // accepting a container, so at most 127 nested containers roundtrip.
            if depth > 127 {
                return Err(invalid(
                    "JSON nesting exceeds the stored document reader limit",
                ));
            }
            consume(total, 2 + values.len().saturating_sub(1))?;
            for value in values {
                walk(value, depth + 1, total)?;
            }
        }
        Value::Object(values) => walk_map(values.iter(), depth, total)?,
        Value::String(value) => consume(total, value.len().saturating_add(2))?,
        _ => consume(total, 1)?, // a lower bound; exact serialization is checked next
    }
    Ok(())
}
fn walk_map<'a>(
    entries: impl IntoIterator<Item = (&'a String, &'a Value)>,
    depth: usize,
    total: &mut usize,
) -> io::Result<()> {
    if depth > 127 {
        return Err(invalid(
            "JSON nesting exceeds the stored document reader limit",
        ));
    }
    consume(total, 2)?;
    let mut first = true;
    for (key, value) in entries {
        consume(total, key.len().saturating_add(3 + usize::from(!first)))?;
        first = false;
        walk(value, depth + 1, total)?;
    }
    Ok(())
}
pub(crate) fn validate_map<'a>(
    entries: impl IntoIterator<Item = (&'a String, &'a Value)>,
) -> io::Result<()> {
    walk_map(entries, 1, &mut 0)
}
pub(crate) fn validate_value(value: &Value) -> io::Result<()> {
    walk(value, 1, &mut 0)
}

pub(crate) fn heap(value: &Value) -> usize {
    match value {
        Value::String(text) => text.capacity(),
        Value::Array(items) => items
            .capacity()
            .saturating_mul(std::mem::size_of::<Value>())
            .saturating_add(items.iter().map(heap).fold(0usize, usize::saturating_add)),
        Value::Object(items) => row(items),
        _ => 0,
    }
}
pub(crate) fn row(items: &Map<String, Value>) -> usize {
    if items.is_empty() {
        return 0;
    }
    items.iter().fold(
        1024usize.saturating_add(items.len().saturating_mul(128)),
        |total, (name, value)| {
            total
                .saturating_add(name.capacity())
                .saturating_add(heap(value))
        },
    )
}

pub(crate) fn blocks(items: &std::collections::BTreeMap<String, Vec<Value>>) -> usize {
    items.iter().fold(1024usize, |total, (key, rows)| {
        total
            .saturating_add(256 + key.capacity())
            .saturating_add(rows.capacity().saturating_mul(std::mem::size_of::<Value>()))
            .saturating_add(rows.iter().map(heap).fold(0usize, usize::saturating_add))
    })
}
