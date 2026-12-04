// AC-CF5 of the one-row cursor PRD: the options of an execution have no batch size.
use krummi_query::ExecuteOptions;

fn main() {
    let _ = ExecuteOptions {
        batch_rows: Some(256),
        ..ExecuteOptions::default()
    };
}
