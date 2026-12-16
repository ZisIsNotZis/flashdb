//! #1390: "created_at >= T" is one sentence with one answer.
//!
//! Before the range binding, a lower bound could only be expressed as a page
//! cursor -- an exclusive (sort value, internal row handle) position. The same
//! business sentence therefore had two answers depending on a handle the author
//! cannot obtain. These tests hold the three acceptances the parent set:
//!
//! 1. one request expresses `created_at >= T` and gets the row at T;
//! 2. the negative control does not lie: a bound outside the data, a value that
//!    is not on any row, and a non-match all behave by the same rule, and the
//!    range is refused where row identity or a key is required;
//! 3. a request written without the new syntax returns byte-identical rows.
use flashdb_engine::model::{AtomicOutcome, Database, Mutation, Schema};
use flashdb_engine::query::ReadRequest;
use flashdb_engine::storage::StorageBackend;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
const T: i64 = 1_760_000_098; // row 14's created_at, deliberately on a real row
const STEP: i64 = 7;

fn setup(backend: StorageBackend) -> (std::path::PathBuf, Database) {
    let root = loop {
        let path = std::env::temp_dir().join(format!(
            "flashdb-range-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{error}"),
        }
    };
    let schema: Schema = serde_json::from_value(json!({"version":1,"entities":{
        "Customer":{"fields":{"segment":{"type":"text"},"customer_id":{"type":"text"}}},
        "Order":{"fields":{
            "order_no":{"type":"text"},
            "customer_id":{"type":"text"},
            "created_at":{"type":"integer"},
            "total_cents":{"type":"integer"}
        },"unique":{"order_no":["order_no"]}}
    }}))
    .unwrap();
    let mut db =
        Database::create_with_backend(root.join("database"), schema, backend).unwrap();
    let mut ops = Vec::new();
    for n in 0..40i64 {
        ops.push(Mutation::Insert {
            entity: "Customer".into(),
            row: json!({
                "segment": if n % 2 == 0 { "main" } else { "alt" },
                "customer_id": format!("C{n:04}")
            })
            .as_object()
            .unwrap()
            .clone(),
        });
        ops.push(Mutation::Insert {
            entity: "Order".into(),
            row: json!({
                "order_no": format!("O{n:06}"),
                "customer_id": format!("C{n:04}"),
                "created_at": 1_760_000_000 + STEP * n,
                "total_cents": 1000 + n
            })
            .as_object()
            .unwrap()
            .clone(),
        });
    }
    db.atomic(&ops).unwrap();
    (root, db)
}

fn request(where_clause: Value, limit: usize) -> ReadRequest {
    serde_json::from_value(json!({"version":1,"blocks":{"q":{"find":{
        "entity":"Order",
        "where":where_clause,
        "select":["order_no","created_at"],
        "order_by":["created_at"],
        "limit":limit
    }}}}))
    .unwrap()
}

fn created_ats(db: &Database, where_clause: Value, limit: usize) -> Vec<i64> {
    db.read(request(where_clause, limit))
        .unwrap()
        .blocks
        .remove("q")
        .unwrap()
        .iter()
        .map(|row| row["created_at"].as_i64().unwrap())
        .collect()
}

/// A range and the page cursor compose: walking the window in pages must cover
/// exactly the window, with no gap and no repeat. This is the one composition my
/// other tests do not reach, and "the range works" without it would be a claim
/// about a single page.
#[test]
fn a_range_walks_in_pages_without_gaps_or_repeats() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);
        let whole = created_ats(&db, json!({"created_at":{"gte":T}}), 1000);
        assert_eq!(whole.len(), 40 - 14, "fixture sanity: rows from row 14 on");

        let mut query = request(json!({"created_at":{"gte":T}}), 3);
        let mut seen = Vec::new();
        let mut pages = 0;
        loop {
            let mut execution = db.read(query.clone()).unwrap();
            pages += 1;
            let rows = execution.blocks.remove("q").unwrap();
            assert!(rows.iter().all(|row| row["created_at"].as_i64().unwrap() >= T));
            seen.extend(rows.iter().map(|row| row["created_at"].as_i64().unwrap()));
            let Some(cursor) = execution.continuations.remove("q") else {
                break;
            };
            query.params.insert("cursor".into(), serde_json::to_value(cursor).unwrap());
            query.blocks.get_mut("q").unwrap().find.after =
                Some(serde_json::from_value(json!({"param":"cursor"})).unwrap());
            assert!(pages < 40, "paging did not terminate");
        }
        assert_eq!(seen, whole, "pages must cover the window exactly");
        assert_eq!(pages, 9, "26 rows at 3 per page");

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Acceptance 1: the sentence the author wants, in one request, with T included.
#[test]
fn one_request_expresses_created_at_at_or_after_t_and_keeps_the_row_at_t() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);
        let rows = created_ats(&db, json!({"created_at":{"gte":T}}), 5);
        assert_eq!(
            rows,
            vec![T, T + STEP, T + 2 * STEP, T + 3 * STEP, T + 4 * STEP],
            "gte must include the row whose value is exactly T"
        );

        // The same sentence with a strict bound must drop T -- otherwise ">="
        // and ">" are the same predicate with two names.
        let strict = created_ats(&db, json!({"created_at":{"gt":T}}), 1);
        assert_eq!(strict, vec![T + STEP]);

        // The boundary is a real value comparison, not a row-identity trick:
        // "at or after T" and "after T-1" select the same rows, and the author
        // never has to obtain a handle to write either of them.
        assert_eq!(
            created_ats(&db, json!({"created_at":{"gt":T - 1}}), 5),
            rows,
            "gte T and gt T-1 must name the same set"
        );

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Acceptance 2: the control does not lie.
#[test]
fn out_of_range_and_non_comparable_values_do_not_produce_rows_and_ranges_are_refused_where_a_value_is_required(
) {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, db) = setup(backend);

        // A bound above every real row: empty, not "the last row".
        assert_eq!(
            created_ats(&db, json!({"created_at":{"gte":9_000_000_000i64}}), 10),
            Vec::<i64>::new()
        );
        // An interval that contains no row: empty, not the nearest row.
        assert_eq!(
            created_ats(&db, json!({"created_at":{"gt":T,"lt":T + STEP}}), 10),
            Vec::<i64>::new()
        );
        // Equal lower and upper bound is exactly one row, not two.
        assert_eq!(created_ats(&db, json!({"created_at":{"gte":T,"lte":T}}), 10), vec![T]);
        // A bound whose type differs from its field is refused, not compared
        // across types and not silently treated as "matches nothing".
        let mistyped = db.read(request(json!({"created_at":{"gte":"1"}}), 10));
        assert!(
            mistyped.is_err(),
            "a text bound on an integer field must be refused: {:?}",
            mistyped.map(|result| result.blocks)
        );
        // Text fields compare in text order, with the same inclusivity rule.
        let segment_request: Value = json!({"version":1,"blocks":{"q":{"find":{
            "entity":"Customer",
            "where":{"segment":{"gte":"main"}},
            "select":["segment"],
            "order_by":["segment"],
            "limit":100
        }}}});
        let segment_request: ReadRequest = serde_json::from_value(segment_request).unwrap();
        let segments: Vec<Value> = db
            .read(segment_request)
            .unwrap()
            .blocks
            .remove("q")
            .unwrap();
        assert_eq!(segments.len(), 20);
        assert!(segments.iter().all(|row| row["segment"] == json!("main")));

        // Composition: two range fields in one predicate map are conjunctive.
        let rows = created_ats(
            &db,
            json!({"created_at":{"gte":T},"customer_id":{"gte":"C0014"}}),
            3,
        );
        assert_eq!(rows, vec![T, T + STEP, T + 2 * STEP]);

        // The negative control must be able to fail: the same request with the
        // bound one step higher loses exactly the first row.
        let shifted = created_ats(&db, json!({"created_at":{"gte":T + STEP}}), 3);
        assert_eq!(shifted, vec![T + STEP, T + 2 * STEP, T + 3 * STEP]);
        assert_ne!(rows, shifted);

        // A range cannot select a row identity...
        let identity = db.read(request(json!({"_ref":{"gte":1}}), 10));
        assert!(
            identity.is_err(),
            "a range must not be accepted as a row identity: {:?}",
            identity.map(|result| result.blocks)
        );
        // ...and an empty range is an author error, not "match everything".
        let empty = db.read(request(json!({"created_at":{}}), 10));
        assert!(empty.is_err(), "an unbounded range must be refused");
        // A non-scalar bound is refused before any row is read.
        let nested = db.read(request(json!({"created_at":{"gte":{"a":1}}}), 10));
        assert!(nested.is_err(), "a container bound must be refused");

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Acceptance 3: nobody using the old syntax gets a different answer.
#[test]
fn requests_without_the_new_syntax_return_the_same_rows_as_before() {
    for backend in [StorageBackend::Legacy, StorageBackend::Btree] {
        let (root, mut db) = setup(backend);
        let equality = created_ats(&db, json!({"customer_id":{"value":"C0007"}}), 10);
        assert_eq!(equality, vec![1_760_000_000 + STEP * 7]);
        let param: ReadRequest = serde_json::from_value(json!({"version":1,"params":{"c":"C0008"},"blocks":{"q":{"find":{
            "entity":"Order","where":{"customer_id":{"param":"c"}},
            "select":["order_no","created_at"],"order_by":["created_at"],"limit":10
        }}}}))
        .unwrap();
        let via_param: Vec<Value> = db.read(param).unwrap().blocks.remove("q").unwrap();
        assert_eq!(via_param, vec![json!({"order_no":"O000008","created_at":1_760_000_056i64})]);

        // Unfiltered ordering and limit are unchanged.
        assert_eq!(created_ats(&db, json!({}), 3), vec![1_760_000_000, 1_760_000_007, 1_760_000_014]);

        // A join shape that never mentions a range keeps its parent-derived rows.
        let join: ReadRequest = serde_json::from_value(json!({"version":1,"blocks":{
            "c":{"find":{"entity":"Customer","where":{"segment":{"value":"main"}},
                  "select":["customer_id"],"order_by":["customer_id"],"limit":3}},
            "q":{"needs":["c"],"find":{"entity":"Order","select":["order_no","created_at"],
                  "order_by":["created_at"],"limit":3,
                  "join":{"from":"c","on":{"customer_id":"customer_id"}}}}
        }}))
        .unwrap();
        let joined = db.read(join).unwrap().blocks.remove("q").unwrap();
        let mut expected = Vec::new();
        for n in [0i64, 2, 4] {
            expected.push(json!({"order_no":format!("O{n:06}"),"created_at":1_760_000_000 + STEP * n}));
        }
        assert_eq!(joined, expected);

        // A range and an equality on different fields compose without moving
        // the equality result.
        db.atomic(&[Mutation::Insert {
            entity: "Order".into(),
            row: json!({"order_no":"O000099","customer_id":"C0007",
                        "created_at":T + 1,"total_cents":1})
                .as_object()
                .unwrap()
                .clone(),
        }])
        .unwrap();
        let composed = created_ats(
            &db,
            json!({"customer_id":{"value":"C0007"},"created_at":{"gte":T}}),
            10,
        );
        assert_eq!(composed, vec![T + 1]);

        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
