// AC-CF5 of the one-row cursor PRD: the cursor has no read by batches.
use krummi::{Store, StoreOptions};

fn main() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
    )
    .unwrap();
    let args = statement.args();
    let mut cursor = statement.execute(&read, &args, &Default::default()).unwrap();
    let _ = cursor.next_batch();
}
