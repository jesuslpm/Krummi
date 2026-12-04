// AC-CF2 of the one-row cursor PRD: while a row is lent, the cursor is not used, so describing its columns then does
// not compile.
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
    let _ = cursor.columns();
    let _ = row.len();
}
