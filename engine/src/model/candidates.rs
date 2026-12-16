//! The one access-path ladder a read may use, in priority order:
//! primary-ordered, logical row identity, a declared unique key, a learned
//! physical layout, then a learned in-memory representation. A scan is what
//! remains when none of them answers.
//!
//! #1809: this used to live inline in `Database::read`, which meant the
//! program-internal `read_one`/`read_many` -- the ordinary "do two things in one
//! request" shape -- could not reach any of it and always scanned. Keeping the
//! ladder in one function is what makes the two request shapes comparable: a
//! change to the choice is a change for both or for neither.
use super::*;
use crate::adaptive::{query_keys, Pattern, ReadSession};
use crate::query::CandidateRows;

/// The pieces an access-path choice needs, borrowed separately from `Database`:
/// a program branch holds `&mut self` so it can commit later, and therefore
/// cannot call a `&self` method that would borrow the whole database.
pub(super) struct CandidateSource<'a> {
    pub(super) engine: &'a Engine,
    pub(super) catalog: &'a Catalog,
    pub(super) adaptive: &'a std::cell::RefCell<crate::adaptive::AdaptiveState>,
}

impl Database {
    pub(super) fn candidate_source(&self) -> CandidateSource<'_> {
        CandidateSource {
            engine: &self.engine,
            catalog: &self.catalog,
            adaptive: &self.adaptive,
        }
    }
}
impl CandidateSource<'_> {
    pub(super) fn block_candidates(
        &self,
        block: &str,
        find: &crate::query::Find,
        params: &BTreeMap<String, Value>,
        blocks: &BTreeMap<String, Vec<Value>>,
        parents: &BTreeMap<String, String>,
        by_name: &BTreeMap<String, crate::query::Find>,
        patterns: &BTreeMap<String, Pattern>,
        session: &std::cell::RefCell<ReadSession>,
    ) -> io::Result<Option<CandidateRows>> {
        if let Some(candidates) = self.engine.primary_ordered_candidates(find, params)? {
            return Ok(Some(candidates));
        }
        // Logical row identity is an ordinary complete access path, including
        // when supplied by an associated block. It never requires learning, and
        // other predicates still run below.
        if find.predicates.contains_key("_ref")
            || find
                .join
                .as_ref()
                .is_some_and(|join| join.on.contains_key("_ref"))
        {
            let mut documents = BTreeMap::new();
            let mut handles = std::collections::BTreeSet::new();
            let mut cached_bytes = 0usize;
            for key in query_keys(find, params, blocks, &["_ref".to_string()])? {
                if let Some(reference) = key[0].as_u64() {
                    if let Some(document) = self.engine.get(find.entity.as_bytes(), reference)? {
                        handles.insert(reference);
                        if cached_bytes.saturating_add(document.len() + 128) <= 256 * 1024 {
                            cached_bytes += document.len() + 128;
                            documents.insert(reference, document);
                        }
                    }
                }
            }
            return Ok(Some(CandidateRows {
                handles: handles.into_iter().collect(),
                access_path: "primary_key",
                documents,
            }));
        }
        let definition = &self.catalog.schema.entities[&find.entity];
        // An index can serve a field only if the binding names a finite set of
        // values: equality names one, `in` names several and is looked up once
        // per member. A range or an inequality names no bucket, so a shape that
        // needs one is not a candidate. `names_finite_values` is the single
        // place that decides this, so a new filter form cannot be forgotten
        // here (#1441; #1433 fixed the same shape of bug for ranges).
        let equality = |field: &String| {
            find.predicates
                .get(field)
                .is_some_and(crate::query::Binding::names_finite_values)
        };
        let candidate = definition.unique.iter().find(|(_, fields)| {
            fields.iter().all(|field| {
                equality(field)
                    || find
                        .join
                        .as_ref()
                        .is_some_and(|join| join.on.contains_key(field))
            })
        });
        if let Some((constraint, fields)) = candidate {
            let keys = query_keys(find, params, blocks, fields)?;
            if !keys.iter().any(|key| key.iter().any(Value::is_null)) {
                let mut handles = std::collections::BTreeSet::new();
                for key in keys {
                    let encoded = serde_json::to_vec(&key).map_err(io::Error::other)?;
                    if let Some(reference) = self.engine.unique_lookup(
                        find.entity.as_bytes(),
                        constraint.as_bytes(),
                        &encoded,
                    )? {
                        handles.insert(reference);
                    }
                }
                return Ok(Some(CandidateRows {
                    handles: handles.into_iter().collect(),
                    access_path: "unique",
                    documents: BTreeMap::new(),
                }));
            }
        }
        if let Some(candidate) =
            self.engine
                .physical_candidates(find, params, blocks, parents, by_name)?
        {
            return Ok(Some(candidate));
        }
        if let Some(pattern) = patterns.get(block) {
            let keys = query_keys(find, params, blocks, &pattern.fields)?;
            let mut state = self.adaptive.borrow_mut();
            if let Some(handles) = state.lookup(pattern, self.engine.csn(), &keys) {
                return Ok(Some(CandidateRows {
                    handles,
                    access_path: "learned_secondary",
                    documents: BTreeMap::new(),
                }));
            }
            if state.prepare_build(pattern) {
                session.borrow_mut().start(block, pattern.clone());
            }
        }
        Ok(None)
    }

    /// #1809: one program-internal read. It asks the same ladder a block asks,
    /// then hands the answer back through the same learning accounting, so a
    /// `read_many` both serves from and feeds what earlier reads taught. The
    /// caller passes `None` when the staged overlay can see this entity; a
    /// candidate set computed from stored rows cannot see an unpublished insert
    /// or delete.
    pub(super) fn program_rows(
        &self,
        block: &str,
        find: &crate::query::Find,
        staged: &super::stage::StagedBlock<'_>,
    ) -> io::Result<crate::query::ReadExecution> {
        let request = crate::query::ReadRequest {
            version: 1,
            params: BTreeMap::new(),
            blocks: BTreeMap::from([(
                block.to_owned(),
                crate::query::ReadBlock {
                    needs: Vec::new(),
                    find: find.clone(),
                },
            )]),
        };
        let plan = crate::query::ReadPlan::prepare(request)?;
        let parents = BTreeMap::from([(block.to_owned(), find.entity.clone())]);
        let by_name = BTreeMap::from([(block.to_owned(), find.clone())]);
        let patterns: BTreeMap<String, Pattern> = Pattern::from_find(find)
            .map(|pattern| (block.to_owned(), pattern))
            .into_iter()
            .collect();
        let session = std::cell::RefCell::new(ReadSession::default());
        let usable = !staged.has_overlay(&find.entity);
        let attempt = plan.execute_with_candidates(
            staged,
            |name, find, params, blocks| {
                if !usable {
                    return Ok(None);
                }
                self.block_candidates(
                    name, find, params, blocks, &parents, &by_name, &patterns, &session,
                )
            },
            |name, handle, row| {
                session
                    .borrow_mut()
                    .row(name, handle, row, self.adaptive.borrow().remaining_budget());
            },
        );
        let result = match attempt {
            Ok(result) => result,
            Err(error) => {
                self.adaptive.borrow_mut().abandon(session.into_inner());
                return Err(error);
            }
        };
        let mut state = self.adaptive.borrow_mut();
        for (name, pattern) in &patterns {
            if let Some(work) = result.work.get(name) {
                state.observe(pattern.clone(), work);
            }
        }
        state.finish(session.into_inner(), self.engine.csn());
        drop(state);
        let finds: Vec<_> = parents
            .iter()
            .map(|(name, _)| (name.clone(), find.clone()))
            .collect();
        self.engine
            .observe_physical(&finds, &parents, &BTreeMap::new(), &result.work)?;
        Ok(result)
    }
}

impl CandidateSource<'_> {
    /// #1809: the row identities the ladder says a one-row selector can match.
    /// `read_one` then re-tests each against the selector and still reports
    /// ambiguity, so a narrowed set cannot change the answer -- only the rows
    /// examined. No observation is recorded here: a selector read examines rows
    /// it does not return, which is not the shape the learning rule admits.
    pub(super) fn candidate_handles(
        &self,
        find: &crate::query::Find,
        staged: &super::stage::StagedBlock<'_>,
    ) -> io::Result<Option<Vec<u64>>> {
        if staged.has_overlay(&find.entity) {
            return Ok(None);
        }
        let block = "one";
        let parents = BTreeMap::from([(block.to_owned(), find.entity.clone())]);
        let by_name = BTreeMap::from([(block.to_owned(), find.clone())]);
        let patterns: BTreeMap<String, Pattern> = Pattern::from_find(find)
            .map(|pattern| (block.to_owned(), pattern))
            .into_iter()
            .collect();
        let session = std::cell::RefCell::new(ReadSession::default());
        let candidate = self.block_candidates(
            block,
            find,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &parents,
            &by_name,
            &patterns,
            &session,
        )?;
        Ok(candidate.map(|rows| rows.handles))
    }
}

impl Database {
    /// Learning accounting for one completed read, whichever request shape ran
    /// it. #1809: keeping this beside `block_candidates` is what stops a
    /// program-internal read from only *using* what a block read learned.
    pub(super) fn record_read(
        &self,
        finds: &[(String, crate::query::Find)],
        parents: &BTreeMap<String, String>,
        params: &BTreeMap<String, Value>,
        patterns: BTreeMap<String, Pattern>,
        session: ReadSession,
        result: &crate::query::ReadExecution,
    ) -> io::Result<()> {
        let mut state = self.adaptive.borrow_mut();
        for (block, pattern) in patterns {
            if let Some(work) = result.work.get(&block) {
                state.observe(pattern, work);
            }
        }
        state.finish(session, self.engine.csn());
        drop(state);
        self.engine
            .observe_physical(finds, parents, params, &result.work)
    }
}
