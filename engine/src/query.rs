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
///
/// `Param` and `Literal` are the equality forms; [`Binding::is_equality`] is the
/// only thing that may key a lookup, a learned pattern or a layout identity. The
/// other three (`Range`, `NotEqual`, `AnyOf`) are filters: each is evaluated in
/// this module's predicate pass and nowhere else. Anything that needs one value
/// from a predicate calls `resolve`, which refuses all three rather than
/// guessing which value the author meant.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Binding {
    Param(Parameter),
    Literal(Literal),
    Range(Range),
    NotEqual(NotEqual),
    AnyOf(AnyOf),
}

/// A comparison against one field. Every present bound must hold, so bounds
/// compose conjunctively; at least one must be present. The domain is the same
/// one `order_by` sorts in: integers compare numerically, text compares by byte
/// order, and a value of another kind never matches.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gt: Option<Bound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gte: Option<Bound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lt: Option<Bound>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lte: Option<Bound>,
}

/// `{ "ne": <bound> }`: the single value this field must not equal.
///
/// #1441: this is the widening direction. Equality against a crossed kind
/// answers "no" for every row, because `atom(a) == atom(b)` is false; naively
/// inverting that comparison would answer "yes" for every row and turn a filter
/// into no filter -- the failure #1433 fixed for ranges, arriving from the other
/// side. So the kind check happens *before* the inversion: a bound outside the
/// value's own domain can only answer "not satisfied".
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NotEqual {
    pub ne: Bound,
}

/// `{ "in": [<bound>, ...] }`: a disjunction over one field's values.
///
/// #1441: the disjunction node is shaped as "this field is one of these" rather
/// than "this clause OR that clause". A cross-field disjunction cannot answer
/// its own hard question on the schema-less path: a branch whose bound has no
/// comparable value evaluates to false, which silently deletes that branch, and
/// the author cannot tell "the other half did not match" from "the other half
/// never ran". Here every member is an assertion about the same row's same
/// value, so a member that is not comparable is false *for that row*: the result
/// can only under-include. It cannot lose a different field's branch, because
/// there is no other field. With a schema, a mistyped member is refused at
/// prepare time instead of being quietly false.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AnyOf {
    #[serde(rename = "in")]
    pub members: Vec<Bound>,
}

/// A bound is a literal or a parameter, like any other binding value.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Bound {
    Param(Parameter),
    Value(Value),
}
impl Bound {
    fn resolve<'a>(&'a self, params: &'a BTreeMap<String, Value>) -> io::Result<&'a Value> {
        match self {
            Self::Param(parameter) => params
                .get(&parameter.param)
                .ok_or_else(|| invalid(format!("unbound parameter {}", parameter.param))),
            Self::Value(value) => Ok(value),
        }
    }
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
            match binding {
                Binding::Range(range) => range.validate(params)?,
                Binding::NotEqual(inner) => inner.validate(params)?,
                Binding::AnyOf(inner) => inner.validate(params)?,
                _ => crate::budget::validate_value(binding.resolve(params)?)?,
            }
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
    /// The single value an equality predicate compares against.
    ///
    /// A filter form has no single value, so every caller that needs one -- a
    /// page cursor, a learned key, a layout identity, a join -- gets an explicit
    /// refusal instead of a silently chosen value. That refusal is what keeps
    /// the newer syntax out of the physical layer and out of row identity.
    pub(crate) fn resolve<'a>(
        &'a self,
        params: &'a BTreeMap<String, Value>,
    ) -> io::Result<&'a Value> {
        match self {
            Self::Param(p) => params
                .get(&p.param)
                .ok_or_else(|| invalid(format!("unbound parameter {}", p.param))),
            Self::Literal(l) => Ok(&l.value),
            Self::Range(_) => Err(invalid(
                "a range predicate has no single value; it is only valid as a find predicate",
            )),
            // The same refusal, for the same reason: neither a negation nor a
            // disjunction names one value a lookup key or a layout could use.
            Self::NotEqual(_) | Self::AnyOf(_) => Err(invalid(
                "an inequality or disjunction predicate has no single value; \
                 it is only valid as a find predicate",
            )),
        }
    }

    /// Whether this binding names exactly one value, which is the only shape
    /// that may key a unique lookup or a layout identity. Everything else is a
    /// filter that has to see the row.
    pub(crate) fn is_equality(&self) -> bool {
        matches!(self, Self::Param(_) | Self::Literal(_))
    }

    /// Whether this binding names a finite set of values that an index can
    /// look up -- equality (one value) or `in` (several). `Range` and `ne`
    /// name no bucket, so an index candidate cannot be built from them.
    pub(crate) fn names_finite_values(&self) -> bool {
        matches!(self, Self::Param(_) | Self::Literal(_) | Self::AnyOf(_))
    }

    /// The finite set of key values this binding names, or `None` if it names
    /// no bucket at all.
    ///
    /// #1441: equality names one value; `in` names a finite set of them. Both
    /// can be looked up in a learned index, which is keyed by value and takes a
    /// list of keys -- so an `in` request can reuse a layout learned from plain
    /// equality reads. Without this, the one-request form could never learn or
    /// hit, and it fell back to a full scan (measured: 6000 rows examined for a
    /// 15-row answer, against 15 for three equality calls). `Range` and `ne`
    /// name no bucket: they are unbounded or open-ended, so they stay out.
    pub(crate) fn key_values(&self, params: &BTreeMap<String, Value>) -> io::Result<Option<Vec<Value>>> {
        Ok(match self {
            Self::Param(_) | Self::Literal(_) => Some(vec![self.resolve(params)?.clone()]),
            Self::AnyOf(inner) => {
                let mut values = Vec::with_capacity(inner.members.len());
                for member in &inner.members {
                    values.push(member.resolve(params)?.clone());
                }
                Some(values)
            }
            Self::Range(_) | Self::NotEqual(_) => None,
        })
    }

    /// Whether `value` satisfies this predicate. Equality keeps the historical
    /// `atom` comparison; a range compares in the ordering domain `order_by`
    /// uses, so "not before" means the same thing in a predicate and in a sort.
    fn matches(&self, value: &Value, params: &BTreeMap<String, Value>) -> io::Result<bool> {
        match self {
            Self::Param(_) | Self::Literal(_) => Ok(atom(value)? == atom(self.resolve(params)?)?),
            Self::Range(range) => range.matches(value, params),
            Self::NotEqual(inner) => inner.matches(value, params),
            Self::AnyOf(inner) => inner.matches(value, params),
        }
    }

    /// The present bounds of any filter predicate, or `None` for an equality
    /// binding. The schema layer needs these to type-check a bound against its
    /// field before any row is read; it must not call `resolve`, which refuses
    /// every filter form on purpose.
    ///
    /// #1441: this is the single hook that lists "the values a filter compares
    /// against", so a new filter form missing from here would skip schema type
    /// checking entirely -- the hole that let a mistyped range bound reach the
    /// row pass before #1433.
    pub(crate) fn filter_bounds<'a>(
        &'a self,
        params: &'a BTreeMap<String, Value>,
    ) -> io::Result<Option<Vec<(String, &'a Value)>>> {
        match self {
            Self::Range(range) => range
                .bounds()
                .into_iter()
                .filter_map(|(name, bound)| {
                    bound.map(|bound| Ok((name.to_string(), bound.resolve(params)?)))
                })
                .collect::<io::Result<Vec<_>>>()
                .map(Some),
            Self::NotEqual(inner) => Ok(Some(vec![("ne".into(), inner.ne.resolve(params)?)])),
            Self::AnyOf(inner) => inner
                .members
                .iter()
                .enumerate()
                .map(|(index, member)| Ok((format!("in[{index}]"), member.resolve(params)?)))
                .collect::<io::Result<Vec<_>>>()
                .map(Some),
            _ => Ok(None),
        }
    }
}

impl Range {
    fn bounds(&self) -> [(&'static str, Option<&Bound>); 4] {
        [
            ("gt", self.gt.as_ref()),
            ("gte", self.gte.as_ref()),
            ("lt", self.lt.as_ref()),
            ("lte", self.lte.as_ref()),
        ]
    }

    /// Validate every present bound before any storage read. A comparison over
    /// a non-scalar is an author error, not a row that quietly fails to match.
    fn validate(&self, params: &BTreeMap<String, Value>) -> io::Result<()> {
        if self.bounds().iter().all(|(_, bound)| bound.is_none()) {
            return Err(invalid("a range predicate requires at least one bound"));
        }
        for (name, bound) in self.bounds() {
            let Some(bound) = bound else { continue };
            let value = bound.resolve(params)?;
            crate::budget::validate_value(value)?;
            match value {
                Value::Number(number)
                    if number.as_i64().is_some() || number.as_u64().is_some() => {}
                Value::String(_) => {}
                _ => {
                    return Err(invalid(format!(
                        "range bound {name} requires an integer or text value"
                    )))
                }
            }
        }
        Ok(())
    }

    /// Every present bound must hold. A value outside the comparable subset
    /// never matches; a bound of a different kind never matches. Neither can
    /// widen the result set.
    ///
    /// #1433: the last sentence is load-bearing and used to be false. `Atom`
    /// derives `Ord` over `Null < Bool < Integer < Text` because `order_by`
    /// promises that cross-kind order for sorting. Reusing that same `Ord` for
    /// a predicate made `created_at < "zzz"` true for every integer row and
    /// `status > 0` true for every text row -- a filter that silently stopped
    /// filtering. A predicate has no such promise, so a crossed pair is
    /// incomparable here and can only answer "not satisfied". Together with
    /// `resolve` refusing a range as a single value, this is what keeps a range
    /// from widening on the schema-less path, where no field type exists to
    /// reject a mistyped bound before the rows are read.
    fn matches(&self, value: &Value, params: &BTreeMap<String, Value>) -> io::Result<bool> {
        let Some(left) = comparison_atom(value) else {
            return Ok(false);
        };
        for (name, bound) in self.bounds() {
            let Some(bound) = bound else { continue };
            let Some(right) = comparison_atom(bound.resolve(params)?) else {
                return Ok(false);
            };
            if !comparable_pair(&left, &right) {
                return Ok(false);
            }
            let holds = match name {
                "gt" => left > right,
                "gte" => left >= right,
                "lt" => left < right,
                _ => left <= right,
            };
            if !holds {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl NotEqual {
    fn validate(&self, params: &BTreeMap<String, Value>) -> io::Result<()> {
        crate::budget::validate_value(self.ne.resolve(params)?)?;
        atom(self.ne.resolve(params)?)?;
        Ok(())
    }

    /// #1441: the kind check runs *before* the inequality is answered, so a
    /// bound from another domain can never satisfy a negated test. Without this
    /// order, `status != 0` on a text field would select every row -- the
    /// widening mirror of #1433.
    fn matches(&self, value: &Value, params: &BTreeMap<String, Value>) -> io::Result<bool> {
        let left = atom(value)?;
        let right = atom(self.ne.resolve(params)?)?;
        if !comparable_pair(&left, &right) {
            return Ok(false);
        }
        Ok(left != right)
    }
}

impl AnyOf {
    fn validate(&self, params: &BTreeMap<String, Value>) -> io::Result<()> {
        if self.members.is_empty() {
            // An empty member list is almost always a building bug, and its only
            // reading -- "matches nothing" -- looks identical to a real miss.
            return Err(invalid("a disjunction predicate requires at least one member"));
        }
        for member in &self.members {
            crate::budget::validate_value(member.resolve(params)?)?;
            atom(member.resolve(params)?)?;
        }
        Ok(())
    }

    /// Any member may satisfy; a member outside this row value's domain is
    /// false for this row and cannot delete a sibling member's chance, because
    /// every member tests the same value (#1441).
    fn matches(&self, value: &Value, params: &BTreeMap<String, Value>) -> io::Result<bool> {
        let left = atom(value)?;
        for member in &self.members {
            let right = atom(member.resolve(params)?)?;
            if comparable_pair(&left, &right) && left == right {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether two comparable values are in the same ordering domain. `Atom`'s own
/// `Ord` is a total order across variants so that `order_by` can sort mixed
/// columns; a predicate cannot borrow it, because "integer sorts before text"
/// is a display choice, not an answer about a business value.
fn comparable_pair(left: &Atom, right: &Atom) -> bool {
    matches!(
        (left, right),
        (Atom::Integer(_), Atom::Integer(_)) | (Atom::Text(_), Atom::Text(_))
    )
}

/// The comparable subset a range works in: integers and text, ordered exactly
/// as `order_by` orders them. Booleans, nulls and containers are outside it.
fn comparison_atom(value: &Value) -> Option<Atom> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .map(|v| Atom::Integer(i128::from(v)))
            .or_else(|| number.as_u64().map(|v| Atom::Integer(i128::from(v)))),
        Value::String(v) => Some(Atom::Text(v.clone())),
        _ => None,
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
                match binding {
                    // A range selects rows; it cannot name one. `_ref` is a row
                    // identity, so a range there would be an identity test the
                    // engine cannot perform. A negation or a disjunction is an
                    // equality test per member, so `_ref` stays meaningful
                    // there (`"order": [3, 7, 11]` is a real request).
                    Binding::Range(_) if field == "_ref" => {
                        return Err(invalid("a range predicate cannot select a row identity"))
                    }
                    Binding::Range(range) => range.validate(&request.params)?,
                    Binding::NotEqual(inner) => inner.validate(&request.params)?,
                    Binding::AnyOf(inner) => inner.validate(&request.params)?,
                    _ => {
                        atom(binding.resolve(&request.params)?)?;
                    }
                }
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
                        if !binding.matches(value, &self.request.params)? {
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
