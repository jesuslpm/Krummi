// AC-CS10: a cursor borrows its write transaction, so changing the write while the cursor lives does not compile.
use krummi::table::value::Value;
use krummi::{Store, StoreOptions};

fn main() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let table = write.open_table("t").unwrap();
    let statement = krummi_query::prepare(
        &write,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
    )
    .unwrap();
    let args = statement.args();
    let mut cursor = statement.execute(&write, &args, &Default::default()).unwrap();
    write.insert_row(&table, &[("id", Value::I64(1))]).unwrap();
    let _ = cursor.next_batch();
}
