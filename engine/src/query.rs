//! A bounded, general read-request slice: named dependent blocks, relational
//! association, projection and ordered limits. Physical layout is not API syntax.
//! This module deliberately makes no mutation or historical-snapshot claim.

use crate::storage::RowStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};

const MAX_BLOCKS: usize = 32;
const MAX_ROWS: usize = 1000;
const MAX_DOC_BYTES: usize = 65_536;
const MAX_RESULT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    pub version: u32,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    pub blocks: BTreeMap<String, ReadBlock>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReadBlock {
    #[serde(default)]
    pub needs: Vec<String>,
    pub find: Find,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Find {
    pub entity: String,
    #[serde(rename = "where", default)]
    pub predicates: BTreeMap<String, Binding>,
    #[serde(default)]
    pub join: Option<Join>,
    pub select: Vec<String>,
    pub order_by: Vec<String>,
    pub limit: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Binding>,
}

/// Exclusive logical position in the requested ascending order. It contains no
/// page/file address and does not promise a historical snapshot between calls.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PageCursor {
    pub values: Vec<Value>,
    pub reference: u64,
}
impl Find {
    pub(crate) fn page_cursor(
        &self,
        params: &BTreeMap<String, Value>,
    ) -> io::Result<Option<PageCursor>> {
        let Some(binding) = &self.after else {
            return Ok(None);
        };
        let value = binding.resolve(params)?;
        if value.is_null() {
            return Ok(None);
        }
        crate::budget::validate_value(value)?;
        crate::budget::encoded_size(value, MAX_DOC_BYTES, "page cursor exceeds 64 KiB")?;
        let cursor: PageCursor = serde_json::from_value(value.clone())
            .map_err(|error| invalid(format!("invalid page cursor: {error}")))?;
        if cursor.reference == 0 || cursor.values.len() != self.order_by.len() {
            return Err(invalid(
                "page cursor requires one value per order field and a positive identity",
            ));
        }
        for value in &cursor.values {
            atom(value)?;
        }
        Ok(Some(cursor))
    }
}

pub(crate) fn continuations_charge(cursors: &BTreeMap<String, PageCursor>) -> usize {
    cursors.iter().fold(1024usize, |total, (name, cursor)| {
        total
            .saturating_add(256 + name.capacity())
            .saturating_add(cursor.values.capacity() * std::mem::size_of::<Value>())
            .saturating_add(
                cursor
                    .values
                    .iter()
                    .map(crate::budget::heap)
                    .fold(0usize, usize::saturating_add),
            )
    })
}

/// An explicit literal or parameter reference; strings are never parsed as code.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Binding {
    Param(Parameter),
    Literal(Literal),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub param: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Literal {
    pub value: Value,
}

/// A semijoin: all mapped fields must match the SAME source row. Matching
/// multiple parent rows does not duplicate a child in this block's result.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Join {
    pub from: String,
    pub on: BTreeMap<String, String>,
}

pub struct ReadPlan {
    request: ReadRequest,
    order: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ReadExecution {
    /// Compact JSON size of `blocks`, including keys and separators.
    pub encoded_result_bytes: usize,
    #[serde(skip)]
    pub(crate) encoded_continuation_bytes: usize,
    pub blocks: BTreeMap<String, Vec<Value>>,
    /// Separate diagnostics, not required application input or physical hints.
    pub work: BTreeMap<String, ReadWork>,
    /// Present only when that block has further matching rows after its limit.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub continuations: BTreeMap<String, PageCursor>,
}

#[derive(Debug, Default, Serialize)]
pub struct ReadWork {
    pub access_path: &'static str,
    pub rows_examined: u64,
    pub rows_matched: u64,
    pub rows_returned: usize,
    pub elapsed_ns: u64,
    /// JSON bytes decoded by this block, not physical device/cache traffic.
    pub decoded_bytes: u64,
    pub projected_bytes: u64,
}

pub(crate) struct CandidateRows {
    pub handles: Vec<u64>,
    pub access_path: &'static str,
    pub documents: BTreeMap<u64, Vec<u8>>,
}

pub(crate) fn validate_binding_budget(
    params: &BTreeMap<String, Value>,
    blocks: &BTreeMap<String, ReadBlock>,
) -> io::Result<()> {
    crate::budget::validate_map(params.iter())?;
    for block in blocks.values() {
        for binding in block.find.predicates.values() {
            crate::budget::validate_value(binding.resolve(params)?)?;
        }
        if let Some(binding) = &block.find.after {
            crate::budget::validate_value(binding.resolve(params)?)?;
        }
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message.into())
}

fn name(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && !value.contains('\0')
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Atom {
    Null,
    Bool(bool),
    Integer(i128),
    Text(String),
}
impl Atom {
    fn value(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(value) => Value::from(*value),
            Self::Integer(value) => {
                if let Ok(value) = i64::try_from(*value) {
                    Value::from(value)
                } else {
                    Value::from(u64::try_from(*value).expect("JSON integer domain"))
                }
            }
            Self::Text(value) => Value::from(value.clone()),
        }
    }
}

fn selected_charge(key: &(Vec<Atom>, u64), value: &Value) -> usize {
    key.0
        .iter()
        .fold(
            256usize.saturating_add(key.0.capacity().saturating_mul(std::mem::size_of::<Atom>())),
            |charge, atom| {
                charge.saturating_add(match atom {
                    Atom::Text(text) => text.capacity(),
                    _ => 0,
                })
            },
        )
        .saturating_add(crate::budget::heap(value))
}

fn atom(value: &Value) -> io::Result<Atom> {
    match value {
        Value::Null => Ok(Atom::Null),
        Value::Bool(v) => Ok(Atom::Bool(*v)),
        Value::String(v) => Ok(Atom::Text(v.clone())),
        Value::Number(v) => v
            .as_i64()
            .map(|v| Atom::Integer(v as i128))
            .or_else(|| v.as_u64().map(|v| Atom::Integer(v as i128)))
            .ok_or_else(|| invalid("read v1 comparisons support integer numbers only")),
        _ => Err(invalid("read v1 comparisons require scalar values")),
    }
}

impl Binding {
    pub(crate) fn resolve<'a>(
        &'a self,
        params: &'a BTreeMap<String, Value>,
    ) -> io::Result<&'a Value> {
        match self {
            Self::Param(p) => params
                .get(&p.param)
                .ok_or_else(|| invalid(format!("unbound parameter {}", p.param))),
            Self::Literal(l) => Ok(&l.value),
        }
    }
}

impl ReadPlan {
    /// Validate the complete graph and bindings before issuing any storage read.
    pub fn prepare(request: ReadRequest) -> io::Result<Self> {
        validate_binding_budget(&request.params, &request.blocks)?;
        if request.version != 1 {
            return Err(invalid("unsupported read request version"));
        }
        if request.blocks.is_empty() || request.blocks.len() > MAX_BLOCKS {
            return Err(invalid("read request requires 1..32 blocks"));
        }
        crate::budget::encoded_size(&request, MAX_DOC_BYTES, "read request exceeds 64 KiB")?;
        for (block_name, block) in &request.blocks {
            if !name(block_name) || !name(&block.find.entity) {
                return Err(invalid("invalid block or entity name"));
            }
            let f = &block.find;
            f.page_cursor(&request.params)?;
            if !(1..=MAX_ROWS).contains(&f.limit) || f.select.is_empty() || f.order_by.is_empty() {
                return Err(invalid(
                    "find requires projection, ordering and limit in 1..1000",
                ));
            }
            for fields in [&f.select, &f.order_by] {
                if fields.len() > 64
                    || fields.iter().any(|v| !name(v))
                    || fields.iter().collect::<BTreeSet<_>>().len() != fields.len()
                {
                    return Err(invalid("invalid or repeated projection/order field"));
                }
            }
            let dependencies: BTreeSet<_> = block.needs.iter().collect();
            if dependencies.len() != block.needs.len()
                || block
                    .needs
                    .iter()
                    .any(|d| d == block_name || !request.blocks.contains_key(d))
            {
                return Err(invalid("invalid or repeated block dependency"));
            }
            for (field, binding) in &f.predicates {
                if !name(field) {
                    return Err(invalid("invalid predicate field"));
                }
                atom(binding.resolve(&request.params)?)?;
            }
            if let Some(join) = &f.join {
                if !block.needs.contains(&join.from) || join.on.is_empty() || join.on.len() > 8 {
                    return Err(invalid(
                        "join requires a declared dependency and 1..8 field pairs",
                    ));
                }
                let source = &request.blocks[&join.from].find;
                if join
                    .on
                    .iter()
                    .any(|(left, right)| !name(left) || !source.select.contains(right))
                {
                    return Err(invalid(
                        "join source fields must be projected by the dependency",
                    ));
                }
            }
        }
        let mut order: Vec<String> = Vec::new();
        while order.len() < request.blocks.len() {
            let next = request.blocks.iter().find(|(key, block)| {
                !order.contains(key) && block.needs.iter().all(|dep| order.contains(&dep))
            });
            match next {
                Some((key, _)) => order.push(key.clone()),
                None => return Err(invalid("cyclic read dependencies")),
            }
        }
        Ok(Self { request, order })
    }

    /// Runs with one borrowed Engine state. The current engine is single-writer;
    /// no block commits or external writer can intervene during this read call.
    pub fn execute(&self, engine: &impl RowStore) -> io::Result<ReadExecution> {
        self.execute_with_candidates(engine, |_, _, _, _| Ok(None), |_, _, _| {})
    }

    pub(crate) fn execute_with_candidates<F, G>(
        &self,
        engine: &impl RowStore,
        mut lookup: F,
        mut observe_scan: G,
    ) -> io::Result<ReadExecution>
    where
        F: FnMut(
            &str,
            &Find,
            &BTreeMap<String, Value>,
            &BTreeMap<String, Vec<Value>>,
        ) -> io::Result<Option<CandidateRows>>,
        G: FnMut(&str, u64, &serde_json::Map<String, Value>),
    {
        let mut blocks: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut work = BTreeMap::new();
        let mut result_bytes = 2usize;
        let mut retained_bytes = 1024usize;
        let mut continuations = BTreeMap::new();
        for key in &self.order {
            let started = std::time::Instant::now();
            let f = &self.request.blocks[key].find;
            let after = f
                .page_cursor(&self.request.params)?
                .map(|cursor| {
                    Ok::<_, io::Error>((
                        cursor
                            .values
                            .iter()
                            .map(atom)
                            .collect::<io::Result<Vec<_>>>()?,
                        cursor.reference,
                    ))
                })
                .transpose()?;
            let mut eligible = 0usize;
            let mut stats = ReadWork {
                access_path: "scan",
                ..ReadWork::default()
            };
            let source = f.join.as_ref().map(|j| &blocks[&j.from]);
            // Build hashable composite keys from parent rows once, instead of
            // rescanning that result for each candidate child.
            let join_keys: Option<BTreeSet<Vec<Atom>>> = if let Some(join) = &f.join {
                let mut keys = BTreeSet::new();
                for row in source.unwrap() {
                    let values: Option<Vec<&Value>> = join
                        .on
                        .values()
                        .map(|field| row.get(field).filter(|v| !v.is_null()))
                        .collect();
                    if let Some(values) = values {
                        keys.insert(values.into_iter().map(atom).collect::<io::Result<_>>()?);
                    }
                }
                Some(keys)
            } else {
                None
            };
            let mut selected: BTreeMap<(Vec<Atom>, u64), Value> = BTreeMap::new();
            let mut selected_bytes = retained_bytes.saturating_add(1024);
            if !join_keys.as_ref().is_some_and(|keys| keys.is_empty()) {
                let candidates = lookup(key, f, &self.request.params, &blocks)?;
                if let Some(candidate) = &candidates {
                    stats.access_path = candidate.access_path;
                }
                let is_scan = candidates.is_none();
                let mut visit = |handle, doc: &[u8]| {
                    stats.rows_examined += 1;
                    if doc.len() > MAX_DOC_BYTES {
                        return Err(invalid("read source document exceeds 64 KiB"));
                    }
                    stats.decoded_bytes = stats.decoded_bytes.saturating_add(doc.len() as u64);
                    let mut row: Value = serde_json::from_slice(doc)
                        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
                    if !row.is_object() {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            "read source is not an object",
                        ));
                    }
                    if is_scan {
                        observe_scan(key, handle, row.as_object().unwrap());
                    }
                    if f.select
                        .iter()
                        .chain(&f.order_by)
                        .any(|field| field == "_ref")
                        || f.predicates.contains_key("_ref")
                        || f.join
                            .as_ref()
                            .is_some_and(|join| join.on.contains_key("_ref"))
                    {
                        row.as_object_mut()
                            .unwrap()
                            .insert("_ref".into(), Value::from(handle));
                    }
                    for (field, binding) in &f.predicates {
                        let Some(value) = row.get(field) else {
                            return Ok(());
                        };
                        if atom(value)? != atom(binding.resolve(&self.request.params)?)? {
                            return Ok(());
                        }
                    }
                    if let Some(join) = &f.join {
                        let values: Option<Vec<&Value>> = join
                            .on
                            .keys()
                            .map(|field| row.get(field).filter(|v| !v.is_null()))
                            .collect();
                        let Some(values) = values else {
                            return Ok(());
                        };
                        let key = values
                            .into_iter()
                            .map(atom)
                            .collect::<io::Result<Vec<_>>>()?;
                        if !join_keys.as_ref().unwrap().contains(&key) {
                            return Ok(());
                        }
                    }
                    stats.rows_matched += 1;
                    let sort = f
                        .order_by
                        .iter()
                        .map(|field| atom(row.get(field).unwrap_or(&Value::Null)))
                        .collect::<io::Result<Vec<_>>>()?;
                    let position = (sort, handle);
                    if after.as_ref().is_some_and(|after| &position <= after) {
                        return Ok(());
                    }
                    eligible += 1;
                    if selected.len() == f.limit
                        && selected
                            .last_key_value()
                            .is_some_and(|(last, _)| &position >= last)
                    {
                        return Ok(());
                    }
                    if let Some((key, value)) = selected.remove_entry(&position) {
                        selected_bytes =
                            selected_bytes.saturating_sub(selected_charge(&key, &value));
                    }
                    if selected.len() == f.limit {
                        if let Some((key, value)) = selected.pop_last() {
                            selected_bytes =
                                selected_bytes.saturating_sub(selected_charge(&key, &value));
                        }
                    }
                    let projection = f
                        .select
                        .iter()
                        .map(|field| {
                            (
                                field.clone(),
                                row.get(field).cloned().unwrap_or(Value::Null),
                            )
                        })
                        .collect::<serde_json::Map<_, _>>();
                    let projection = Value::Object(projection);
                    selected_bytes =
                        selected_bytes.saturating_add(selected_charge(&position, &projection));
                    if selected_bytes > crate::budget::WORKING_BYTES {
                        return Err(invalid("read working set exceeds 32 MiB allocation budget"));
                    }
                    selected.insert(position, projection);
                    Ok(())
                };
                if let Some(candidate) = candidates {
                    for handle in candidate.handles {
                        let doc = match candidate.documents.get(&handle) {
                            Some(doc) => doc.clone(),
                            None => engine.get(f.entity.as_bytes(), handle)?.ok_or_else(|| {
                                io::Error::new(
                                    ErrorKind::InvalidData,
                                    "dangling indexed read candidate",
                                )
                            })?,
                        };
                        visit(handle, &doc)?;
                    }
                } else {
                    engine.scan_primary(f.entity.as_bytes(), visit)?;
                }
            } else {
                stats.access_path = "empty_dependency";
            }
            if eligible > f.limit {
                if let Some(((sort, reference), _)) = selected.last_key_value() {
                    let cursor = PageCursor {
                        values: sort.iter().map(Atom::value).collect(),
                        reference: *reference,
                    };
                    retained_bytes = retained_bytes.saturating_add(
                        256 + key.len()
                            + cursor.values.capacity() * std::mem::size_of::<Value>()
                            + cursor.values.iter().map(crate::budget::heap).sum::<usize>(),
                    );
                    continuations.insert(key.clone(), cursor);
                }
            }
            let rows: Vec<_> = selected.into_values().collect();
            stats.rows_returned = rows.len();
            let encoded_rows = crate::budget::encoded_size(
                &rows,
                MAX_RESULT_BYTES.saturating_sub(result_bytes),
                "read result exceeds 4 MiB",
            )?;
            stats.projected_bytes = encoded_rows as u64;
            result_bytes += encoded_rows
                + serde_json::to_vec(key).map_err(io::Error::other)?.len()
                + 1
                + usize::from(!blocks.is_empty());
            if result_bytes > MAX_RESULT_BYTES {
                return Err(invalid("read result exceeds 4 MiB"));
            }
            retained_bytes = retained_bytes
                .saturating_add(256 + key.len())
                .saturating_add(rows.capacity() * std::mem::size_of::<Value>())
                .saturating_add(rows.iter().map(crate::budget::heap).sum::<usize>());
            if retained_bytes > crate::budget::WORKING_BYTES {
                return Err(invalid("read working set exceeds 32 MiB allocation budget"));
            }
            blocks.insert(key.clone(), rows);
            stats.elapsed_ns = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
            work.insert(key.clone(), stats);
        }
        let encoded_continuation_bytes = if continuations.is_empty() {
            0
        } else {
            crate::budget::encoded_size(
                &continuations,
                MAX_RESULT_BYTES,
                "read continuation metadata exceeds 4 MiB",
            )?
        };
        Ok(ReadExecution {
            blocks,
            work,
            encoded_result_bytes: result_bytes,
            continuations,
            encoded_continuation_bytes,
        })
    }
}
