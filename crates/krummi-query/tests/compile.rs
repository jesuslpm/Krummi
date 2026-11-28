//! AC-CS10 at compile time (CS5 of the queries PRD, *Salida*): the values a cursor lends borrow their transaction, and a
//! cursor of a write transaction does not survive a change of it.

#[test]
fn ac_cs10_values_and_cursors_borrow_their_transaction() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
}
