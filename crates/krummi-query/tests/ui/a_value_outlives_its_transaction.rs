// AC-CS10: a text read from a row borrows the transaction's pages, so using it after the transaction ends does not
// compile.
use krummi::table::value::Value;
use krummi::{Store, StoreOptions};

fn main() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let kept: Value<'_>;
    {
        let read = store.read().unwrap();
        let statement = krummi_query::prepare(
            &read,
            r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#,
        )
        .unwrap();
        let args = statement.args();
        let mut cursor = statement.execute(&read, &args, &Default::default()).unwrap();
        let batch = cursor.next_batch().unwrap();
        kept = batch.row(0).unwrap().value(0).unwrap();
    }
    drop(kept);
}
