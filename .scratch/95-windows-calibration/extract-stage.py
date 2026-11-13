"""One-time mechanical extraction of the already-tested mutation projection.

The generated module is ordinary maintained Rust; this script refuses a second
extraction. Semantics changes belong in source and their regression tests.
"""
from pathlib import Path
import re

root=Path(__file__).resolve().parents[2]
path=root/"engine/src/model.rs"
source=path.read_text(encoding="utf-8")
assert "mod stage;" not in source
start=source.index("    pub(crate) fn apply(\n")
end=source.index("\n    fn resolve_one(",start)
original=source[start:end]
loop_start=original.index("        for mutation in mutations {\n")
loop_end=original.index("        inserted.retain(")
body=original[loop_start+len("        for mutation in mutations {\n"):loop_end]
assert body.endswith("        }\n")
body=body[:-len("        }\n")]
body="\n".join(line[4:] if line.startswith("    ") else line for line in body.split("\n"))
body=body.replace("self.resolve_one(","self.catalog.resolve_one(")
body=re.sub(r'\bself(?=\s*\.schema)',"self.catalog",body)
for name in ("engine","old","projected","inserted","next"):
    body=re.sub(r'\b'+name+r'\b',"self."+name,body)
body=body.replace("AtomicOutcome::ConditionFailed","StageAction::ConditionFailed")
body+="        Ok(if matches!(mutation, Mutation::Insert { .. }) { StageAction::Inserted(reference) } else { StageAction::Applied })\n"
commit_start=original.index("        let outcome = if engine.group_open()")
finish=original[loop_end:commit_start]
empty='''        if ops.is_empty() {
            return Ok(AtomicOutcome::Unchanged { csn: engine.csn() });
        }
'''
assert empty in finish
finish=finish.replace(empty,"").replace("self.schema","catalog.schema")
commit=original[commit_start:]
assert commit.endswith("    }\n")
commit=commit[:-len("    }\n")]
header='''//! Private request overlay: reads see earlier staged writes; nothing is
//! published until the final net effect passes validation and commits once.
use super::*;

type Row = Map<String, Value>;
type Rows = BTreeMap<(String, u64), Option<Row>>;
pub(crate) enum StageAction { Applied, Inserted(u64), ConditionFailed }
pub(crate) struct StagedBlock<'a> {
    catalog: &'a Catalog,
    engine: &'a Engine,
    old: Rows,
    projected: Rows,
    inserted: Vec<u64>,
    next: io::Result<u64>,
}
pub(crate) struct Changes { old: Rows, projected: Rows, inserted: Vec<u64>, ops: Vec<Op> }

impl<'a> StagedBlock<'a> {
    pub fn new(catalog: &'a Catalog, engine: &'a Engine) -> Self {
        Self { catalog, engine, old: BTreeMap::new(), projected: BTreeMap::new(),
            inserted: Vec::new(), next: engine.next_handle() }
    }
    /// The caller has validated mutation shape/types against this catalog.
    pub fn apply_validated(&mut self, mutation: &Mutation) -> io::Result<StageAction> {
'''
middle='''    }
    pub fn finish(self) -> io::Result<Changes> {
        let Self { catalog, engine: _, old, projected, mut inserted, next: _ } = self;
'''
footer='''        Ok(Changes { old, projected, inserted, ops })
    }
}

impl Changes {
    pub fn commit(self, engine: &mut Engine, block_id: &[u8], adaptive: &mut crate::adaptive::AdaptiveState) -> io::Result<AtomicOutcome> {
        let Self { old, projected, inserted, ops } = self;
        if ops.is_empty() { return Ok(AtomicOutcome::Unchanged { csn: engine.csn() }); }
'''
module=header+body+middle+finish+footer+commit+"    }\n}\n"
replacement='''    pub(crate) fn apply(
        &self,
        engine: &mut Engine,
        block_id: &[u8],
        mutations: &[Mutation],
        adaptive: &mut crate::adaptive::AdaptiveState,
    ) -> io::Result<AtomicOutcome> {
        let mut staged = stage::StagedBlock::new(self, engine);
        for mutation in mutations {
            match staged.apply_validated(mutation)? {
                stage::StageAction::ConditionFailed => return Ok(AtomicOutcome::ConditionFailed),
                stage::StageAction::Inserted(reference) => debug_assert!(reference > 0),
                stage::StageAction::Applied => {},
            }
        }
        staged.finish()?.commit(engine, block_id, adaptive)
    }
'''
target=root/"engine/src/model/stage.rs"
target.parent.mkdir(exist_ok=True)
assert not target.exists()
target.write_text(module,encoding="utf-8")
source=source[:start]+replacement+source[end:]
source=source.replace("const CATALOG_ENTITY:","mod stage;\n\nconst CATALOG_ENTITY:",1)
path.write_text(source,encoding="utf-8")
print("Extracted existing projection and commit logic into model/stage.rs")
