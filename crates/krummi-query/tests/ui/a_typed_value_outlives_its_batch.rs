// AC-LT3 of the typed reads PRD: a text read by position borrows its batch, as the dynamic value does, so using it
// after the next batch does not compile.
use krummi::{Store, StoreOptions};
use krummi_query::Text;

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
    let batch = cursor.next_batch().unwrap();
    let kept = batch.row(0).unwrap().get::<Text>(0).unwrap();
    let _next = cursor.next_batch();
    drop(kept);
}
