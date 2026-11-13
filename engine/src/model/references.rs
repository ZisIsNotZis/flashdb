//! Optional identity references. Only declared fields create checks or reverse
//! entries. Validation sees the final private state, allowing reparenting and
//! child/parent deletion in either mutation order within one atomic request.
use super::*;
type Rows = BTreeMap<(String, u64), Option<Map<String, Value>>>;

impl Catalog {
    pub(super) fn reference_violation(
        &self,
        engine: &Engine,
        old: &Rows,
        projected: &Rows,
    ) -> io::Result<Option<(String, String)>> {
        if self.references.is_empty() {
            return Ok(None);
        }
        let violation = |spec: &ReferenceSpec, unique: bool| {
            Some((
                spec.source.clone(),
                format!(
                    "{}_{}",
                    spec.field,
                    if unique {
                        "reverse_unique"
                    } else {
                        "reference"
                    }
                ),
            ))
        };
        // Every final outgoing reference has a final live target. Null is absent.
        for ((entity, _), row) in projected {
            let Some(row) = row else {
                continue;
            };
            for spec in self.references.iter().filter(|spec| &spec.source == entity) {
                let Some(target) = row[&spec.field].as_u64() else {
                    continue;
                };
                let exists = match projected.get(&(spec.target.clone(), target)) {
                    Some(row) => row.is_some(),
                    None => engine.get(spec.target.as_bytes(), target)?.is_some(),
                };
                if !exists {
                    return Ok(violation(spec, false));
                }
            }
        }
        // Deleting a target is restricted only by sources surviving this same
        // request. Stop at the first unchanged live reverse witness.
        for ((entity, target), row) in projected {
            if row.is_some() || old[&(entity.clone(), *target)].is_none() {
                continue;
            }
            for spec in self.references.iter().filter(|spec| &spec.target == entity) {
                let mut blocked = false;
                engine.scan_reverse(
                    spec.source.as_bytes(),
                    spec.field.as_bytes(),
                    *target,
                    |source| {
                        if !projected.contains_key(&(spec.source.clone(), source)) {
                            blocked = true;
                            return Ok(false);
                        }
                        Ok(true)
                    },
                )?;
                if blocked {
                    return Ok(violation(spec, false));
                }
            }
        }
        // Affected unique reverse groups combine final staged owners with
        // surviving existing owners; staged removals never block a swap.
        for spec in self.references.iter().filter(|spec| spec.unique) {
            let mut targets: BTreeMap<u64, u64> = BTreeMap::new();
            for ((entity, source), row) in projected {
                if entity != &spec.source {
                    continue;
                }
                if let Some(target) = row.as_ref().and_then(|row| row[&spec.field].as_u64()) {
                    if targets.insert(target, *source).is_some() {
                        return Ok(violation(spec, true));
                    }
                }
            }
            for (target, source) in targets {
                let mut blocked = false;
                engine.scan_reverse(
                    spec.source.as_bytes(),
                    spec.field.as_bytes(),
                    target,
                    |current| {
                        if current != source
                            && !projected.contains_key(&(spec.source.clone(), current))
                        {
                            blocked = true;
                            return Ok(false);
                        }
                        Ok(true)
                    },
                )?;
                if blocked {
                    return Ok(violation(spec, true));
                }
            }
        }
        Ok(None)
    }
}
