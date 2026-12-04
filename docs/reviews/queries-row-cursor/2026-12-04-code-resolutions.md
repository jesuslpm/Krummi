# One-row cursor code review resolutions

Resolutions of [2026-12-04-code.md](2026-12-04-code.md). Append-only: each update is dated and keeps the earlier ones. A
claimed fix stays unverified until a follow-up review confirms it.

## 2026-12-04

Review record: [2026-12-04-code.md](2026-12-04-code.md), reviewed range `702f69d5..a8c721f0`, wrapper status `violation`
(`.atl/skill-registry.md` changed during the run; nothing was reverted), thread `01a2400d-3041-7313-8ade-5ac4b5f86847`;
telemetry: coordinator `gpt-6.1-sol` / `high`, reviewer `krummi-review` `gpt-6.1-sol` / `high`. The report's verdict,
quoted: "Changes requested: two major acceptance gaps remain open (R1, R2)." The status is not an approval. None of
Codex's recorded events names the registry, which Gentle AI generates; which process wrote it is not proved. The user
accepted the change and asked for the exception of `e9252cec`.

### R1 — major: AC-CF6 is declared satisfied without the required N11 measurements

- Disposition: partly fixed; the rest waived by the user.
- Evidence: the finding is correct: N11 (annotation of 2026-11-20 to the tables PRD) asks for one round of every load, and
  ten to twenty rounds of the affected ones and of those more than 3 % apart in it.
- Done on both machines: the round of every load and ten rounds of W33 to W35. On Kubuntu, twenty rounds more of W33
  with the base against itself, because its ten rounds gave 0.959. On Windows, ten rounds of the loads apart. Figures in
  the execution document, L12 to L15.
- Waived: ten rounds of the eleven loads apart on Kubuntu were still running when the user closed the measurement
  («Yo lo daría por cerrado, quiero avanzar»). None of them runs the query module.
- Status: not reviewed again.

### R2 — major: AC-CF1 lacks required coverage after uncommitted table changes

- Disposition: fixed in `c50b0728`.
- Fix: the 10,000 generated queries run also in a write that deleted, replaced and added rows of every table, with the
  same oracle (`random_plans.rs`); the directed matrix has the covering entries and the intersection, compares whole
  rows, and runs in the write and in a read after it (`row_cursor.rs`); a sort that spills in a changed write compares
  every row (`spill.rs`).
- Checks: fmt and clippy exit 0; `cargo test --workspace` 1550 passed, 0 failed, 38 ignored. RDD of `f45a0e4f..33c6db42`
  (risk, reliability): approved, lineage `review-b5113871dca6eb4a`.
- Status: claimed fixed, unverified: the user closed the run without a follow-up review.
