// AC-CF2 of the one-row cursor PRD: the row the cursor lends is readable until its next read, so reading it after
// the next read does not compile.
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
    let row = cursor.next().unwrap().unwrap();
    let _next = cursor.next();
    let _ = row.len();
}
