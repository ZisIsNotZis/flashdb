//! Parameters supplied once, explicit references, bounded for-each expansion.
use crate::model::{AtomicRequest, Mutation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Expression {
    Parameter {
        param: String,
    },
    Item {
        item: String,
    },
    Literal {
        value: Value,
    },
    Negate {
        negate: Box<Expression>,
    },
    Positive {
        positive: Box<Expression>,
    },
    Ordinal {
        ordinal: bool,
    },
    Variable {
        var: String,
        #[serde(default)]
        path: String,
    },
    Add {
        add: Vec<Expression>,
    },
    Multiply {
        multiply: Vec<Expression>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    ForEach {
        source: Expression,
        steps: Vec<Step>,
    },
    Insert {
        entity: String,
        row: BTreeMap<String, Expression>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bind: Option<String>,
    },
    ReadOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Expression>,
        select: Vec<String>,
        bind: String,
    },
    ReadMany {
        entity: String,
        #[serde(rename = "where", default)]
        predicates: BTreeMap<String, Expression>,
        select: Vec<String>,
        order_by: Vec<String>,
        max_rows: usize,
        bind: String,
    },
    Set {
        name: String,
        value: Expression,
    },
    Adjust {
        entity: String,
        reference: Expression,
        field: String,
        delta: Expression,
        #[serde(default)]
        after_at_least: Option<Expression>,
    },
    AdjustOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Expression>,
        field: String,
        delta: Expression,
        #[serde(default)]
        after_at_least: Option<Expression>,
    },
    ReplaceOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Expression>,
        row: BTreeMap<String, Expression>,
    },
    DeleteOne {
        entity: String,
        #[serde(rename = "where")]
        predicates: BTreeMap<String, Expression>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AtomicProgram {
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub on_condition_miss: Option<Vec<Step>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returning: Option<BTreeMap<String, crate::query::ReadBlock>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum AtomicInput {
    Program(AtomicProgram),
    Request(AtomicRequest),
}

impl AtomicInput {
    pub fn prepare(self) -> io::Result<AtomicRequest> {
        match self {
            Self::Program(program) => program.prepare(),
            Self::Request(request) => Ok(request),
        }
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message.into())
}

impl Expression {
    pub(crate) fn validate_bounds(&self, depth: usize, fuel: &mut usize) -> io::Result<()> {
        if depth > 127 || *fuel == 0 {
            return Err(invalid("expression structure budget exceeded"));
        }
        *fuel -= 1;
        match self {
            Self::Literal { value } => crate::budget::validate_value(value),
            Self::Negate { negate } => negate.validate_bounds(depth + 1, fuel),
            Self::Positive { positive } => positive.validate_bounds(depth + 1, fuel),
            Self::Add { add } | Self::Multiply { multiply: add } => {
                if add.len() != 2 {
                    return Err(invalid("arithmetic requires exactly two operands"));
                }
                for value in add {
                    value.validate_bounds(depth + 1, fuel)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn resolve(
        &self,
        params: &BTreeMap<String, Value>,
        item: Option<&Value>,
        ordinal: Option<usize>,
    ) -> io::Result<Value> {
        self.resolve_with(params, item, ordinal, &BTreeMap::new())
    }
    pub(crate) fn resolve_with(
        &self,
        params: &BTreeMap<String, Value>,
        item: Option<&Value>,
        ordinal: Option<usize>,
        variables: &BTreeMap<String, Value>,
    ) -> io::Result<Value> {
        match self {
            Self::Variable { var, path } => variables
                .get(var)
                .and_then(|value| value.pointer(path))
                .cloned()
                .ok_or_else(|| invalid(format!("unbound variable {var}{path}"))),
            Self::Add { add: operands } | Self::Multiply { multiply: operands } => {
                if operands.len() != 2 {
                    return Err(invalid("arithmetic requires exactly two operands"));
                }
                let left = operands[0]
                    .resolve_with(params, item, ordinal, variables)?
                    .as_i64()
                    .ok_or_else(|| invalid("arithmetic requires signed integers"))?;
                let right = operands[1]
                    .resolve_with(params, item, ordinal, variables)?
                    .as_i64()
                    .ok_or_else(|| invalid("arithmetic requires signed integers"))?;
                let result = if matches!(self, Self::Add { .. }) {
                    left.checked_add(right)
                } else {
                    left.checked_mul(right)
                };
                result
                    .map(Value::from)
                    .ok_or_else(|| invalid("integer arithmetic overflow"))
            }
            Self::Parameter { param } => params
                .get(param)
                .cloned()
                .ok_or_else(|| invalid(format!("unbound parameter {param}"))),
            Self::Item { item: pointer } => item
                .and_then(|item| item.pointer(pointer))
                .cloned()
                .ok_or_else(|| invalid(format!("unbound item pointer {pointer}"))),
            Self::Literal { value } => Ok(value.clone()),
            Self::Ordinal { ordinal: enabled } => {
                if !enabled {
                    return Err(invalid("ordinal expression requires true"));
                }
                ordinal
                    .map(|n| Value::from(n as u64))
                    .ok_or_else(|| invalid("ordinal is only available inside for_each"))
            }
            Self::Positive { positive } => {
                let value = positive.resolve_with(params, item, ordinal, variables)?;
                if value.as_i64().is_none_or(|n| n <= 0) {
                    return Err(invalid(
                        "positive expression requires a positive signed integer",
                    ));
                }
                Ok(value)
            }
            Self::Negate { negate } => {
                let value = negate.resolve_with(params, item, ordinal, variables)?;
                let number = value
                    .as_i64()
                    .ok_or_else(|| invalid("negation requires a signed integer"))?;
                Ok(Value::from(
                    number
                        .checked_neg()
                        .ok_or_else(|| invalid("integer negation overflow"))?,
                ))
            }
        }
    }
}

fn values(
    fields: &BTreeMap<String, Expression>,
    params: &BTreeMap<String, Value>,
    item: Option<&Value>,
    ordinal: Option<usize>,
) -> io::Result<BTreeMap<String, Value>> {
    fields
        .iter()
        .map(|(field, value)| Ok((field.clone(), value.resolve(params, item, ordinal)?)))
        .collect()
}

fn expand(
    steps: &[Step],
    params: &BTreeMap<String, Value>,
    item: Option<&Value>,
    ordinal: Option<usize>,
    depth: usize,
    fuel: &mut usize,
    out: &mut Vec<Mutation>,
) -> io::Result<()> {
    if depth > 4 {
        return Err(invalid("program nesting exceeds four levels"));
    }
    for step in steps {
        if *fuel == 0 {
            return Err(invalid("program expansion work budget exceeded"));
        }
        *fuel -= 1;
        let mutation = match step {
            Step::ForEach { source, steps } => {
                let source = source.resolve(params, item, ordinal)?;
                let rows = source
                    .as_array()
                    .ok_or_else(|| invalid("for_each source must be an array"))?;
                if rows.len() > 1000 {
                    return Err(invalid("for_each has more than 1000 items"));
                }
                for (index, row) in rows.iter().enumerate() {
                    if *fuel == 0 {
                        return Err(invalid("program expansion work budget exceeded"));
                    }
                    *fuel -= 1;
                    expand(steps, params, Some(row), Some(index), depth + 1, fuel, out)?;
                }
                continue;
            }
            Step::Insert { bind: Some(_), .. }
            | Step::ReadOne { .. }
            | Step::ReadMany { .. }
            | Step::Set { .. }
            | Step::Adjust { .. } => {
                return Err(invalid("stateful program requires Database::execute_input; it cannot be compiled without database state"));
            }
            Step::Insert {
                entity,
                row,
                bind: None,
            } => Mutation::Insert {
                entity: entity.clone(),
                row: values(row, params, item, ordinal)?
                    .into_iter()
                    .collect::<Map<_, _>>(),
            },
            Step::AdjustOne {
                entity,
                predicates,
                field,
                delta,
                after_at_least,
            } => {
                let delta = delta
                    .resolve(params, item, ordinal)?
                    .as_i64()
                    .ok_or_else(|| invalid("adjust delta must be a signed integer"))?;
                let minimum = after_at_least
                    .as_ref()
                    .map(|value| {
                        value
                            .resolve(params, item, ordinal)?
                            .as_i64()
                            .ok_or_else(|| invalid("guard bound must be a signed integer"))
                    })
                    .transpose()?;
                Mutation::AdjustOne {
                    entity: entity.clone(),
                    predicates: values(predicates, params, item, ordinal)?,
                    field: field.clone(),
                    delta,
                    after_at_least: minimum,
                }
            }
            Step::ReplaceOne {
                entity,
                predicates,
                row,
            } => Mutation::ReplaceOne {
                entity: entity.clone(),
                predicates: values(predicates, params, item, ordinal)?,
                row: values(row, params, item, ordinal)?.into_iter().collect(),
            },
            Step::DeleteOne { entity, predicates } => Mutation::DeleteOne {
                entity: entity.clone(),
                predicates: values(predicates, params, item, ordinal)?,
            },
        };
        if out.len() >= 1000 {
            return Err(invalid("expanded block exceeds 1000 mutations"));
        }
        out.push(mutation);
    }
    Ok(())
}

impl AtomicProgram {
    pub fn prepare(&self) -> io::Result<AtomicRequest> {
        crate::budget::validate_map(self.params.iter())?;
        if let Some(blocks) = &self.returning {
            crate::query::validate_binding_budget(&self.params, blocks)?;
        }
        validate_steps(&self.steps, 0, &mut 10_000)?;
        if let Some(fallback) = &self.on_condition_miss {
            validate_steps(fallback, 0, &mut 10_000)?;
        }
        crate::budget::encoded_size(self, 65_536, "atomic program exceeds 64 KiB")?;
        let mut fuel = 10_000;
        let mut mutations = Vec::new();
        expand(
            &self.steps,
            &self.params,
            None,
            None,
            0,
            &mut fuel,
            &mut mutations,
        )?;
        let fallback = self
            .on_condition_miss
            .as_ref()
            .map(|steps| {
                let mut mutations = Vec::new();
                expand(
                    steps,
                    &self.params,
                    None,
                    None,
                    0,
                    &mut fuel,
                    &mut mutations,
                )?;
                Ok::<_, io::Error>(mutations)
            })
            .transpose()?;
        let returning = self
            .returning
            .as_ref()
            .map(|blocks| crate::query::ReadRequest {
                version: 1,
                params: self.params.clone(),
                blocks: blocks.clone(),
            });
        if let Some(query) = &returning {
            crate::query::ReadPlan::prepare(query.clone())?;
        }
        let request = AtomicRequest {
            mutations,
            on_condition_miss: fallback,
            returning,
        };
        crate::budget::encoded_size(&request, 65_536, "expanded request exceeds 64 KiB")?;
        Ok(request)
    }
}

pub(crate) fn validate_steps(steps: &[Step], depth: usize, fuel: &mut usize) -> io::Result<()> {
    if depth > 4 {
        return Err(invalid("program nesting exceeds four levels"));
    }
    for step in steps {
        if *fuel == 0 {
            return Err(invalid("program structure budget exceeded"));
        }
        *fuel -= 1;
        match step {
            Step::Adjust {
                reference,
                delta,
                after_at_least,
                ..
            } => {
                for expression in std::iter::once(reference)
                    .chain(std::iter::once(delta))
                    .chain(after_at_least)
                {
                    expression.validate_bounds(0, fuel)?;
                }
            }
            Step::Set { value, .. } => value.validate_bounds(0, fuel)?,
            Step::ReadOne { predicates, .. } | Step::ReadMany { predicates, .. } => {
                for expression in predicates.values() {
                    expression.validate_bounds(0, fuel)?;
                }
            }
            Step::ForEach { source, steps } => {
                source.validate_bounds(0, fuel)?;
                validate_steps(steps, depth + 1, fuel)?;
            }
            Step::Insert { row, .. } => {
                for expression in row.values() {
                    expression.validate_bounds(0, fuel)?;
                }
            }
            Step::ReplaceOne {
                predicates, row, ..
            } => {
                for expression in predicates.values().chain(row.values()) {
                    expression.validate_bounds(0, fuel)?;
                }
            }
            Step::DeleteOne { predicates, .. } => {
                for expression in predicates.values() {
                    expression.validate_bounds(0, fuel)?;
                }
            }
            Step::AdjustOne {
                predicates,
                delta,
                after_at_least,
                ..
            } => {
                for expression in predicates
                    .values()
                    .chain(std::iter::once(delta))
                    .chain(after_at_least)
                {
                    expression.validate_bounds(0, fuel)?;
                }
            }
        }
    }
    Ok(())
}

/// Complete-set read: max_rows is an assertion, never a truncating limit.
pub(crate) fn many_request(
    entity: &str,
    predicates: BTreeMap<String, Value>,
    select: &[String],
    order_by: &[String],
    max_rows: usize,
) -> crate::query::ReadRequest {
    use crate::query::{Binding, Find, Literal, ReadBlock, ReadRequest};
    ReadRequest {
        version: 1,
        params: BTreeMap::new(),
        blocks: BTreeMap::from([(
            "rows".into(),
            ReadBlock {
                needs: Vec::new(),
                find: Find {
                    entity: entity.into(),
                    predicates: predicates
                        .into_iter()
                        .map(|(k, value)| (k, Binding::Literal(Literal { value })))
                        .collect(),
                    join: None,
                    select: select.to_vec(),
                    order_by: order_by.to_vec(),
                    limit: max_rows,
                    after: None,
                },
            },
        )]),
    }
}
