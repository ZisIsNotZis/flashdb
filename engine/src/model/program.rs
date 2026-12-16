//! Stateful programs share the ordinary private mutation overlay and final-net
//! constraint commit. Intermediate reads never publish learned representations.
use super::*;
use crate::program::{AtomicInput, AtomicProgram, Expression, Step};
use stage::{StageAction, StagedBlock};

fn name(value: &str) -> io::Result<()> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return Err(invalid(
            "variable names require 1..128 ASCII letters, digits or underscores",
        ));
    }
    Ok(())
}

impl Database {
    /// Execute the whole intent, including reads of stored values and earlier
    /// private writes. Parameters, arithmetic and row identities stay server-side.
    pub fn execute_input(&mut self, input: &AtomicInput) -> io::Result<AtomicExecution> {
        self.validate_input(input)?;
        let timing = self.grouping.begin(1);
        let result = self.execute_input_validated(input);
        self.grouping.finish(timing);
        result
    }
    pub fn execute_inputs(
        &mut self,
        inputs: &[AtomicInput],
    ) -> Result<BatchExecution, BatchFailure> {
        self.execute_batch_inner(inputs, Self::validate_input, Self::execute_input_validated)
    }
    fn validate_input(&self, input: &AtomicInput) -> io::Result<()> {
        match input {
            AtomicInput::Request(request) => self.validate_atomic(request),
            AtomicInput::Program(program) => {
                self.healthy()?;
                crate::budget::validate_map(program.params.iter())?;
                crate::program::validate_steps(&program.steps, 0, &mut 10_000)?;
                self.validate_program_steps(&program.steps)?;
                if let Some(steps) = &program.on_condition_miss {
                    crate::program::validate_steps(steps, 0, &mut 10_000)?;
                    self.validate_program_steps(steps)?;
                }
                if let Some(blocks) = &program.returning {
                    crate::query::validate_binding_budget(&program.params, blocks)?;
                    self.prepare_read(crate::query::ReadRequest {
                        version: 1,
                        params: program.params.clone(),
                        blocks: blocks.clone(),
                    })?;
                }
                crate::budget::encoded_size(program, 65_536, "atomic program exceeds 64 KiB")?;
                if program.steps.is_empty() {
                    return Err(invalid("program requires at least one step"));
                }
                Ok(())
            }
        }
    }
    fn validate_program_steps(&self, steps: &[Step]) -> io::Result<()> {
        for step in steps {
            let (entity, predicates, row, adjust, select, bind) = match step {
                Step::ForEach { steps, .. } => {
                    self.validate_program_steps(steps)?;
                    continue;
                }
                Step::Set { name: variable, .. } => {
                    name(variable)?;
                    continue;
                }
                Step::ReadMany {
                    entity,
                    predicates,
                    select,
                    order_by,
                    max_rows,
                    bind,
                } => {
                    name(bind)?;
                    prepare_schema_read(
                        self.schema(),
                        crate::program::many_request(
                            entity,
                            predicates
                                .keys()
                                .map(|k| (k.clone(), Value::Null))
                                .collect(),
                            select,
                            order_by,
                            *max_rows,
                        ),
                    )?;
                    continue;
                }
                Step::ReadOne {
                    entity,
                    predicates,
                    select,
                    bind,
                } => (
                    entity,
                    Some(predicates),
                    None,
                    None,
                    Some(select),
                    Some(bind),
                ),
                Step::Insert { entity, row, bind } => {
                    (entity, None, Some(row), None, None, bind.as_ref())
                }
                Step::Adjust { entity, field, .. } => (entity, None, None, Some(field), None, None),
                Step::AdjustOne {
                    entity,
                    predicates,
                    field,
                    ..
                } => (entity, Some(predicates), None, Some(field), None, None),
                Step::ReplaceOne {
                    entity,
                    predicates,
                    row,
                } => (entity, Some(predicates), Some(row), None, None, None),
                Step::DeleteOne { entity, predicates } => {
                    (entity, Some(predicates), None, None, None, None)
                }
            };
            let definition = self
                .schema()
                .entities
                .get(entity)
                .ok_or_else(|| invalid("unknown schema entity"))?;
            if let Some(bind) = bind {
                name(bind)?;
            }
            if let Some(predicates) = predicates {
                if predicates.is_empty() {
                    return Err(invalid("one-row operation requires a nonempty selector"));
                }
                for field in predicates.keys() {
                    if field == "_ref" {
                        continue;
                    }
                    let field = definition
                        .fields
                        .get(field)
                        .ok_or_else(|| invalid("unknown selector field"))?;
                    if field.kind == FieldType::Json {
                        return Err(invalid("JSON fields cannot be compared"));
                    }
                }
            }
            if let Some(row) = row {
                if row.len() != definition.fields.len()
                    || row
                        .keys()
                        .any(|field| !definition.fields.contains_key(field))
                {
                    return Err(invalid("row must provide exactly the declared fields"));
                }
            }
            if let Some(field) = adjust {
                if definition.fields.get(field).map(|field| &field.kind)
                    != Some(&FieldType::Integer)
                {
                    return Err(invalid("adjust requires an integer field"));
                }
            }
            if let Some(select) = select {
                if select.is_empty()
                    || select.len() > 65
                    || select
                        .iter()
                        .any(|field| field != "_ref" && !definition.fields.contains_key(field))
                {
                    return Err(invalid("read_one requires declared projection fields"));
                }
            }
        }
        Ok(())
    }
    fn execute_input_validated(&mut self, input: &AtomicInput) -> io::Result<AtomicExecution> {
        let AtomicInput::Program(program) = input else {
            let AtomicInput::Request(request) = input else {
                unreachable!()
            };
            return self.execute_atomic_validated(request);
        };
        let main = self.run_program_branch(program, &program.steps)?;
        let fallback = if main == AtomicOutcome::ConditionFailed {
            program
                .on_condition_miss
                .as_ref()
                .map(|steps| self.run_program_branch(program, steps))
                .transpose()?
        } else {
            None
        };
        let returning = program
            .returning
            .as_ref()
            .map(|blocks| crate::query::ReadRequest {
                version: 1,
                params: program.params.clone(),
                blocks: blocks.clone(),
            });
        self.finish_execution(main, fallback, returning.as_ref())
    }
    fn run_program_branch(
        &mut self,
        program: &AtomicProgram,
        steps: &[Step],
    ) -> io::Result<AtomicOutcome> {
        self.healthy()?;
        if !self.engine.group_open() {
            self.maintain()?;
        }
        let attempt = (|| {
            let mut staged = StagedBlock::new(&self.catalog, &self.engine);
            let mut runtime = Runtime {
                params: &program.params,
                variables: BTreeMap::new(),
                fuel: 10_000,
                mutations: 0,
            };
            // The candidate source borrows the engine/catalog/learning state for
            // exactly the length of the step run, so the commit below can take
            // `&mut self.engine` afterwards.
            let completed = {
                let candidates = self.candidate_source();
                runtime.execute(&candidates, &self.catalog, &mut staged, steps, None, None)?
            };
            if !completed {
                return Ok(AtomicOutcome::ConditionFailed);
            }
            let changes = staged.finish()?;
            let identity = format!("flashdb-atomic-{}", self.engine.csn());
            changes.commit(
                &mut self.engine,
                identity.as_bytes(),
                &mut self.adaptive.borrow_mut(),
            )
        })();
        if let Err(error) = &attempt {
            self.unusable |= error.kind() != ErrorKind::InvalidInput;
        }
        attempt
    }
}

struct Runtime<'a> {
    params: &'a BTreeMap<String, Value>,
    variables: BTreeMap<String, Value>,
    fuel: usize,
    mutations: usize,
}
impl Runtime<'_> {
    fn tick(&mut self) -> io::Result<()> {
        if self.fuel == 0 {
            return Err(invalid("program execution work budget exceeded"));
        }
        self.fuel -= 1;
        Ok(())
    }
    fn resolve(
        &self,
        expression: &Expression,
        item: Option<&Value>,
        ordinal: Option<usize>,
    ) -> io::Result<Value> {
        expression.resolve_with(self.params, item, ordinal, &self.variables)
    }
    fn values(
        &self,
        fields: &BTreeMap<String, Expression>,
        item: Option<&Value>,
        ordinal: Option<usize>,
    ) -> io::Result<BTreeMap<String, Value>> {
        fields
            .iter()
            .map(|(field, value)| Ok((field.clone(), self.resolve(value, item, ordinal)?)))
            .collect()
    }
    fn assign(&mut self, name: &str, value: Value) -> io::Result<()> {
        let previous = self
            .variables
            .get(name)
            .map(crate::budget::heap)
            .unwrap_or(0);
        let used = self
            .variables
            .iter()
            .map(|(key, value)| 256 + key.len() + crate::budget::heap(value))
            .sum::<usize>();
        if (!self.variables.contains_key(name) && self.variables.len() >= 64)
            || used
                .saturating_sub(previous)
                .saturating_add(crate::budget::heap(&value))
                + 256
                + name.len()
                > 8 * 1024 * 1024
        {
            return Err(invalid(
                "program variables exceed 64 names or 8 MiB allocation budget",
            ));
        }
        self.variables.insert(name.to_owned(), value);
        Ok(())
    }
    fn execute(
        &mut self,
        candidates: &super::candidates::CandidateSource<'_>,
        catalog: &Catalog,
        staged: &mut StagedBlock<'_>,
        steps: &[Step],
        item: Option<&Value>,
        ordinal: Option<usize>,
    ) -> io::Result<bool> {
        for step in steps {
            self.tick()?;
            let (mutation, bind) = match step {
                Step::Set { name, value } => {
                    let value = self.resolve(value, item, ordinal)?;
                    self.assign(name, value)?;
                    continue;
                }
                Step::ReadMany {
                    entity,
                    predicates,
                    select,
                    order_by,
                    max_rows,
                    bind,
                } => {
                    let find = crate::query::Find {
                        entity: entity.clone(),
                        predicates: self
                            .values(predicates, item, ordinal)?
                            .into_iter()
                            .map(|(field, value)| {
                                (
                                    field,
                                    crate::query::Binding::Literal(crate::query::Literal {
                                        value,
                                    }),
                                )
                            })
                            .collect(),
                        join: None,
                        select: select.clone(),
                        order_by: order_by.clone(),
                        limit: *max_rows,
                        after: None,
                    };
                    // #1809: the same access-path ladder a read block uses, so a
                    // program-shaped request is served from what earlier reads
                    // learned instead of always scanning.
                    let mut result = candidates.program_rows("rows", &find, staged)?;
                    if !result.continuations.is_empty() {
                        return Err(invalid("read_many complete set exceeds max_rows"));
                    }
                    self.assign(bind, Value::Array(result.blocks.remove("rows").unwrap()))?;
                    continue;
                }
                Step::ReadOne {
                    entity,
                    predicates,
                    select,
                    bind,
                } => {
                    let predicates = self.values(predicates, item, ordinal)?;
                    catalog.validate_mutations(&[Mutation::DeleteOne {
                        entity: entity.clone(),
                        predicates: predicates.clone(),
                    }])?;
                    let lookup = || {
                        let find = crate::query::Find {
                            entity: entity.clone(),
                            predicates: predicates
                                .iter()
                                .map(|(field, value)| {
                                    (
                                        field.clone(),
                                        crate::query::Binding::Literal(crate::query::Literal {
                                            value: value.clone(),
                                        }),
                                    )
                                })
                                .collect(),
                            join: None,
                            select: select.clone(),
                            order_by: select.clone(),
                            limit: 2,
                            after: None,
                        };
                        candidates.candidate_handles(&find, staged)
                    };
                    let Some(value) = staged.read_one_with(entity, &predicates, select, lookup)?
                    else {
                        return Ok(false);
                    };
                    self.assign(bind, value)?;
                    continue;
                }
                Step::ForEach { source, steps } => {
                    let source = self.resolve(source, item, ordinal)?;
                    let rows = source
                        .as_array()
                        .ok_or_else(|| invalid("for_each source must be an array"))?;
                    if rows.len() > 1000 {
                        return Err(invalid("for_each has more than 1000 items"));
                    }
                    for (index, row) in rows.iter().enumerate() {
                        self.tick()?;
                        if !self.execute(candidates, catalog, staged, steps, Some(row), Some(index))? {
                            return Ok(false);
                        }
                    }
                    continue;
                }
                Step::Insert { entity, row, bind } => (
                    Mutation::Insert {
                        entity: entity.clone(),
                        row: self.values(row, item, ordinal)?.into_iter().collect(),
                    },
                    bind.as_deref(),
                ),
                Step::ReplaceOne {
                    entity,
                    predicates,
                    row,
                } => (
                    Mutation::ReplaceOne {
                        entity: entity.clone(),
                        predicates: self.values(predicates, item, ordinal)?,
                        row: self.values(row, item, ordinal)?.into_iter().collect(),
                    },
                    None,
                ),
                Step::DeleteOne { entity, predicates } => (
                    Mutation::DeleteOne {
                        entity: entity.clone(),
                        predicates: self.values(predicates, item, ordinal)?,
                    },
                    None,
                ),
                Step::Adjust {
                    entity,
                    reference,
                    field,
                    delta,
                    after_at_least,
                } => {
                    let reference = self
                        .resolve(reference, item, ordinal)?
                        .as_u64()
                        .filter(|r| *r != 0)
                        .ok_or_else(|| {
                            invalid("adjust reference must be a positive row identity")
                        })?;
                    let delta = self
                        .resolve(delta, item, ordinal)?
                        .as_i64()
                        .ok_or_else(|| invalid("adjust delta must be a signed integer"))?;
                    let minimum = after_at_least
                        .as_ref()
                        .map(|e| {
                            self.resolve(e, item, ordinal)?
                                .as_i64()
                                .ok_or_else(|| invalid("guard bound must be a signed integer"))
                        })
                        .transpose()?;
                    (
                        Mutation::Adjust {
                            entity: entity.clone(),
                            reference,
                            field: field.clone(),
                            delta,
                            after_at_least: minimum,
                        },
                        None,
                    )
                }
                Step::AdjustOne {
                    entity,
                    predicates,
                    field,
                    delta,
                    after_at_least,
                } => {
                    let delta = self
                        .resolve(delta, item, ordinal)?
                        .as_i64()
                        .ok_or_else(|| invalid("adjust delta must be a signed integer"))?;
                    let minimum = after_at_least
                        .as_ref()
                        .map(|e| {
                            self.resolve(e, item, ordinal)?
                                .as_i64()
                                .ok_or_else(|| invalid("guard bound must be a signed integer"))
                        })
                        .transpose()?;
                    (
                        Mutation::AdjustOne {
                            entity: entity.clone(),
                            predicates: self.values(predicates, item, ordinal)?,
                            field: field.clone(),
                            delta,
                            after_at_least: minimum,
                        },
                        None,
                    )
                }
            };
            self.mutations += 1;
            if self.mutations > 1000 {
                return Err(invalid("expanded block exceeds 1000 mutations"));
            }
            catalog.validate_mutations(std::slice::from_ref(&mutation))?;
            match staged.apply_validated(&mutation)? {
                StageAction::ConditionFailed => return Ok(false),
                StageAction::Inserted(reference) => {
                    if let Some(bind) = bind {
                        self.assign(bind, Value::from(reference))?;
                    }
                }
                StageAction::Applied => {}
            }
        }
        Ok(true)
    }
}
