// AC-CF2 of the one-row cursor PRD: a dynamic value read from a row, also of an aggregate, is borrowed from the row,
// so using it after the cursor's next read does not compile.
use krummi::{Store, StoreOptions};

fn main() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let args = statement.args();
    let mut cursor = statement.execute(&read, &args, &Default::default()).unwrap();
    let kept = cursor.next().unwrap().unwrap().value(0).unwrap();
    let _next = cursor.next();
    drop(kept);
}
