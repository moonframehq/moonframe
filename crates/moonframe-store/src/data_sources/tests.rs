#![allow(clippy::unwrap_used)]

use {super::*, std::fs};

fn database() -> Snapshot {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("picked.db");
    let db = Connection::open(&file).unwrap();
    db.execute_batch(r#"
        CREATE TABLE "a""b" ("id" INTEGER PRIMARY KEY, "odd"";--" TEXT, derived TEXT AS (upper("odd"";--")), payload BLOB);
        INSERT INTO "a""b" VALUES (1, 'One', x'0102'), (2, 'two', NULL), (3, 'One', NULL);
        CREATE TABLE second (item TEXT);
        CREATE VIEW hidden AS SELECT 42;
    "#).unwrap();
    drop(db);
    Snapshot::read(fs::File::open(&file).unwrap(), false).unwrap()
}

#[test]
fn readonly_table_identifiers_projection_and_bound_filter() {
    let s = database();
    assert!(s.db.execute("DELETE FROM second", []).is_err());
    let p = s.page(1, &[2, 1], "ONE", 0, 1).unwrap();
    assert_eq!(p["tables"], json!(["a\"b", "second"]));
    assert_eq!(p["columns"], json!(["id", "odd\";--", "payload"]));
    assert_eq!(p["rows"], json!([["One", "1"]]));
    assert_eq!(p["more"], true);
    let last = s.page(1, &[2, 1], "one", 1, 1).unwrap();
    assert_eq!(last["rows"], json!([["One", "3"]]));
    assert_eq!(last["more"], false);
    assert_eq!(
        s.page(1, &[], "' OR 1=1 --", 0, 2).unwrap()["rows"],
        json!([])
    );
    assert_eq!(
        s.page(1, &[3], "", 0, 2).unwrap()["rows"],
        json!([["[2 bytes]"], ["NULL"]])
    );
    assert_eq!(
        s.page(2, &[], "", 0, 2).unwrap()["columns"],
        json!(["item"])
    );
}

#[test]
fn invalid_ordinals_and_unbounded_requests_fail() {
    let s = database();
    for (table, cols, offset, limit) in [
        (0, vec![], 0, 1),
        (3, vec![], 0, 1),
        (1, vec![4], 0, 1),
        (1, vec![2, 2], 0, 1),
        (1, vec![0], 0, 1),
        (1, vec![], 0, 0),
        (1, vec![], 0, 51),
        (1, vec![], usize::MAX, 1),
    ] {
        assert!(s.page(table, &cols, "", offset, limit).is_err());
    }
    assert!(Snapshot::read(&b"not a database"[..], false).is_err());
}

#[test]
fn csv_quotes_newlines_empty_fields_and_literal_wildcards() {
    let text = "\u{feff}city,note,cost\r\n\"A, B\",\"a\"\"b\nc\",2\r\nRio,50%,\r\n";
    let s = Snapshot::read(text.as_bytes(), true).unwrap();
    assert!(s.db.execute("DROP TABLE csv", []).is_err());
    assert_eq!(
        s.page(1, &[], "", 0, 5).unwrap()["rows"],
        json!([["A, B", "a\"b\nc", "2"], ["Rio", "50%", ""]])
    );
    assert_eq!(
        s.page(1, &[2], "%", 0, 1).unwrap()["rows"],
        json!([["50%"]])
    );
    assert_eq!(s.page(1, &[1], "%", 0, 1).unwrap()["rows"], json!([]));
}

#[test]
fn malformed_csv_and_oversized_input_are_refused() {
    for text in [
        "",
        "a,A",
        "a,",
        "a\n\"bad",
        "a\n\"x\"z",
        "a,b\nx",
        "a\nx,y",
        "a\na\"b",
        "a\0",
    ] {
        assert!(Snapshot::read(text.as_bytes(), true).is_err(), "{text}");
    }
    assert!(Snapshot::read(std::io::repeat(0), false).is_err());
    let input = format!("long\n{}", "ä".repeat(400));
    let s = Snapshot::read(input.as_bytes(), true).unwrap();
    assert!(
        s.page(1, &[], "", 0, 1).unwrap()["rows"][0][0]
            .as_str()
            .unwrap()
            .ends_with('…')
    );
}
