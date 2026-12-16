//! Private request overlay: reads see earlier staged writes; nothing is
//! published until the final net effect passes validation and commits once.
use super::*;

type Row = Map<String, Value>;
type Rows = BTreeMap<(String, u64), Option<Row>>;
pub(crate) enum StageAction {
    Applied,
    Inserted(u64),
    ConditionFailed,
}
pub(crate) struct StagedBlock<'a> {
    catalog: &'a Catalog,
    engine: &'a Engine,
    old: Rows,
    projected: Rows,
    inserted: Vec<u64>,
    next: io::Result<u64>,
    charged: usize,
}
pub(crate) struct Changes {
    old: Rows,
    projected: Rows,
    inserted: Vec<u64>,
    ops: Vec<Op>,
    violation: Option<(String, String)>,
}

impl<'a> StagedBlock<'a> {
    /// #1809: does this block hold an unpublished change to `entity`? A
    /// candidate set computed from the stored rows cannot see a staged insert
    /// and would serve a staged delete as still present, so the program path
    /// only takes the physical/learned candidates when this is false.
    pub fn has_overlay(&self, entity: &str) -> bool {
        self.projected.keys().any(|(name, _)| name == entity)
    }
    /// `candidates` is an optional superset of the row identities that can match
    /// `predicates`, produced by the same access-path ladder a read block uses.
    /// Restricting the scan to it cannot change the answer: every matching row
    /// has the key the candidates were looked up by. With `None` the scan is the
    /// whole entity, as before.
    pub fn read_one_with(
        &self,
        entity: &str,
        predicates: &BTreeMap<String, Value>,
        select: &[String],
        candidates: impl FnOnce() -> io::Result<Option<Vec<u64>>>,
    ) -> io::Result<Option<Value>> {
        self.catalog.resolve_one_among(
            self.engine,
            entity,
            predicates,
            &self.projected,
            candidates,
            |reference, row| {
                Value::Object(
                    select
                        .iter()
                        .map(|field| {
                            let value = if field == "_ref" {
                                Value::from(reference)
                            } else {
                                row[field].clone()
                            };
                            (field.clone(), value)
                        })
                        .collect(),
                )
            },
        )
    }
    pub fn new(catalog: &'a Catalog, engine: &'a Engine) -> Self {
        Self {
            catalog,
            engine,
            old: BTreeMap::new(),
            projected: BTreeMap::new(),
            inserted: Vec::new(),
            next: engine.next_handle(),
            charged: 2048,
        }
    }
    /// The caller has validated mutation shape/types against this catalog.
    pub fn apply_validated(&mut self, mutation: &Mutation) -> io::Result<StageAction> {
        let (entity, reference) = match mutation {
            Mutation::Insert { entity, .. } => {
                let r = *self
                    .next
                    .as_ref()
                    .map_err(|_| invalid("row references exhausted"))?;
                self.next = r
                    .checked_add(1)
                    .ok_or_else(|| invalid("row references exhausted"));
                (entity, r)
            }
            Mutation::Replace {
                entity, reference, ..
            }
            | Mutation::Delete { entity, reference }
            | Mutation::Adjust {
                entity, reference, ..
            } => (entity, *reference),
            Mutation::AdjustOne {
                entity, predicates, ..
            }
            | Mutation::ReplaceOne {
                entity, predicates, ..
            }
            | Mutation::DeleteOne {
                entity, predicates, ..
            } => {
                let Some(reference) =
                    self.catalog
                        .resolve_one(self.engine, entity, predicates, &self.projected)?
                else {
                    return Ok(StageAction::ConditionFailed);
                };
                (entity, reference)
            }
        };
        let definition = self
            .catalog
            .schema
            .entities
            .get(entity)
            .ok_or_else(|| invalid("unknown schema entity"))?;
        let key = (entity.clone(), reference);
        if !self.old.contains_key(&key) {
            let row = self
                .engine
                .get(entity.as_bytes(), reference)?
                .map(|doc| {
                    if doc.len() > 65_536 {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            "stored row exceeds 64 KiB",
                        ));
                    }
                    serde_json::from_slice::<Row>(&doc)
                        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))
                })
                .transpose()?;
            if let Some(row) = &row {
                definition
                    .validate_row(row)
                    .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
            }
            let row_charge = row.as_ref().map(crate::budget::row).unwrap_or(0);
            let charge = self
                .charged
                .saturating_add(row_charge.saturating_mul(2))
                .saturating_add(512 + 2 * entity.len());
            if charge > crate::budget::WORKING_BYTES {
                return Err(invalid("atomic staging exceeds 32 MiB allocation budget"));
            }
            self.charged = charge;
            self.old.insert(key.clone(), row.clone());
            self.projected.insert(key.clone(), row);
        }
        let value = match mutation {
            Mutation::Insert { row, .. } => {
                if self.projected[&key].is_some() {
                    return Err(invalid("allocated row reference exists"));
                }
                self.inserted.push(reference);
                Some(row.clone())
            }
            Mutation::Replace { row, .. } | Mutation::ReplaceOne { row, .. } => {
                if self.projected[&key].is_none() {
                    return Ok(StageAction::ConditionFailed);
                }
                Some(row.clone())
            }
            Mutation::Delete { .. } | Mutation::DeleteOne { .. } => {
                if self.projected[&key].is_none() {
                    return Ok(StageAction::ConditionFailed);
                }
                None
            }
            Mutation::Adjust {
                field,
                delta,
                after_at_least,
                ..
            }
            | Mutation::AdjustOne {
                field,
                delta,
                after_at_least,
                ..
            } => {
                if definition.fields.get(field).map(|f| &f.kind) != Some(&FieldType::Integer) {
                    return Err(invalid("adjust requires an integer field"));
                }
                let Some(mut row) = self.projected[&key].clone() else {
                    return Ok(StageAction::ConditionFailed);
                };
                let before = row
                    .get(field)
                    .and_then(Value::as_i64)
                    .ok_or_else(|| invalid("adjust requires a non-null integer"))?;
                let after = before
                    .checked_add(*delta)
                    .ok_or_else(|| invalid("integer adjustment overflow"))?;
                if after_at_least.is_some_and(|minimum| after < minimum) {
                    return Ok(StageAction::ConditionFailed);
                }
                row.insert(field.clone(), Value::from(after));
                Some(row)
            }
        };
        if let Some(row) = &value {
            definition.validate_row(row)?;
        }
        let previous = self.projected[&key]
            .as_ref()
            .map(crate::budget::row)
            .unwrap_or(0);
        let next = value.as_ref().map(crate::budget::row).unwrap_or(0);
        let charge = self.charged.saturating_sub(previous).saturating_add(next);
        if charge > crate::budget::WORKING_BYTES {
            return Err(invalid("atomic staging exceeds 32 MiB allocation budget"));
        }
        self.charged = charge;
        self.projected.insert(key, value);
        Ok(if matches!(mutation, Mutation::Insert { .. }) {
            StageAction::Inserted(reference)
        } else {
            StageAction::Applied
        })
    }
    pub fn finish(self) -> io::Result<Changes> {
        let Self {
            catalog,
            engine,
            old,
            projected,
            mut inserted,
            next: _,
            charged: _,
        } = self;
        let violation = catalog.reference_violation(engine, &old, &projected)?;
        if violation.is_some() {
            return Ok(Changes {
                old,
                projected,
                inserted: Vec::new(),
                ops: Vec::new(),
                violation,
            });
        }
        inserted.retain(|reference| {
            projected
                .iter()
                .any(|((_, r), row)| r == reference && row.is_some())
        });
        let mut ops = Vec::new();
        for ((entity, reference), row) in &projected {
            let before = &old[&(entity.clone(), *reference)];
            if before == row {
                continue;
            }
            // With no declared constraints this loop does no index work.
            for spec in catalog
                .references
                .iter()
                .filter(|spec| &spec.source == entity)
            {
                let previous = before.as_ref().and_then(|row| row[&spec.field].as_u64());
                let next = row.as_ref().and_then(|row| row[&spec.field].as_u64());
                if previous == next {
                    continue;
                }
                if let Some(target) = previous {
                    ops.push(Op::DelReverse {
                        entity: entity.as_bytes().to_vec(),
                        field: spec.field.as_bytes().to_vec(),
                        target,
                        source: *reference,
                    });
                }
                if let Some(target) = next {
                    ops.push(Op::PutReverse {
                        entity: entity.as_bytes().to_vec(),
                        field: spec.field.as_bytes().to_vec(),
                        target,
                        source: *reference,
                    });
                }
            }
            for (constraint, fields) in &catalog.schema.entities[entity].unique {
                let previous = before
                    .as_ref()
                    .map(|row| catalog.schema.entities[entity].unique_value(fields, row))
                    .transpose()?
                    .flatten();
                let next = row
                    .as_ref()
                    .map(|row| catalog.schema.entities[entity].unique_value(fields, row))
                    .transpose()?
                    .flatten();
                if previous == next {
                    continue;
                }
                if let Some(value) = previous {
                    ops.push(Op::DelUnique {
                        entity: entity.as_bytes().to_vec(),
                        field: constraint.as_bytes().to_vec(),
                        value,
                        handle: *reference,
                    });
                }
                if let Some(value) = next {
                    ops.push(Op::PutUnique {
                        entity: entity.as_bytes().to_vec(),
                        field: constraint.as_bytes().to_vec(),
                        value,
                        handle: *reference,
                    });
                }
            }
            ops.push(match row {
                Some(row) => Op::PutDoc {
                    entity: entity.as_bytes().to_vec(),
                    handle: *reference,
                    doc: serde_json::to_vec(row).map_err(io::Error::other)?,
                },
                None => Op::DelDoc {
                    entity: entity.as_bytes().to_vec(),
                    handle: *reference,
                },
            });
        }
        // Bound read-modify-write expansion as well as input JSON. This upper
        // bound includes framing slack; an atomic block is never silently split.
        let expanded_bytes = ops
            .iter()
            .map(|op| match op {
                Op::PutDoc { entity, doc, .. } => entity.len() + doc.len() + 64,
                Op::DelDoc { entity, .. } => entity.len() + 64,
                Op::PutUnique {
                    entity,
                    field,
                    value,
                    ..
                }
                | Op::DelUnique {
                    entity,
                    field,
                    value,
                    ..
                } => entity.len() + field.len() + value.len() + 64,
                Op::PutReverse { entity, field, .. } | Op::DelReverse { entity, field, .. } => {
                    entity.len() + field.len() + 64
                }
            })
            .sum::<usize>();
        if expanded_bytes > 8 * 1024 * 1024 {
            return Err(invalid("atomic block expansion exceeds 8 MiB"));
        }
        Ok(Changes {
            old,
            projected,
            inserted,
            ops,
            violation: None,
        })
    }
}

impl RowStore for StagedBlock<'_> {
    fn get(&self, entity: &[u8], handle: u64) -> io::Result<Option<Vec<u8>>> {
        let name = std::str::from_utf8(entity).map_err(|_| invalid("invalid entity encoding"))?;
        if let Some(row) = self.projected.get(&(name.to_owned(), handle)) {
            return row
                .as_ref()
                .map(|row| serde_json::to_vec(row).map_err(io::Error::other))
                .transpose();
        }
        self.engine.get(entity, handle)
    }
    fn scan_primary<F>(&self, entity: &[u8], mut visitor: F) -> io::Result<()>
    where
        F: FnMut(u64, &[u8]) -> io::Result<()>,
    {
        let name = std::str::from_utf8(entity).map_err(|_| invalid("invalid entity encoding"))?;
        self.engine.scan_primary(entity, |reference, doc| {
            match self.projected.get(&(name.to_owned(), reference)) {
                Some(Some(row)) => visitor(
                    reference,
                    &serde_json::to_vec(row).map_err(io::Error::other)?,
                ),
                Some(None) => Ok(()),
                None => visitor(reference, doc),
            }
        })?;
        for ((entity, reference), row) in &self.projected {
            if entity == name && self.old[&(entity.clone(), *reference)].is_none() {
                if let Some(row) = row {
                    visitor(
                        *reference,
                        &serde_json::to_vec(row).map_err(io::Error::other)?,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl Changes {
    pub fn commit(
        self,
        engine: &mut Engine,
        block_id: &[u8],
        adaptive: &mut crate::adaptive::AdaptiveState,
    ) -> io::Result<AtomicOutcome> {
        let Self {
            old,
            projected,
            inserted,
            ops,
            violation,
        } = self;
        if let Some((entity, constraint)) = violation {
            return Ok(AtomicOutcome::ConstraintViolation { entity, constraint });
        }
        if ops.is_empty() {
            return Ok(AtomicOutcome::Unchanged { csn: engine.csn() });
        }
        let outcome = if engine.group_open() {
            engine.commit_block_grouped(block_id, &ops)?
        } else {
            engine.commit_block(block_id, &ops)?
        };
        match outcome {
            Outcome::Committed { csn } => {
                adaptive.committed(&old, &projected, csn);
                Ok(AtomicOutcome::Committed { csn, inserted })
            }
            Outcome::AlreadyCommitted { csn } => Ok(AtomicOutcome::Replayed { csn }),
            Outcome::Conflict(c) => Ok(AtomicOutcome::ConstraintViolation {
                entity: String::from_utf8_lossy(&c.entity).into(),
                constraint: String::from_utf8_lossy(&c.field).into(),
            }),
        }
    }
}
