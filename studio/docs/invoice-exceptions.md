# Filter the invoice demo and keep notes attached

Open the [embedded invoice demo](../README.md#try-the-invoice-demo). Press
**F5** to reconcile, then **4** for Exceptions. Click a filter or press **F7**
to cycle through All exceptions, Differences, Duplicates and Missing counterpart.
The line below the filters shows distinct IDs, original row counts, amounts
in parentheses and the signed net (invoices minus payments) for that filter.
It counts complete groups, not just the rows visible in the grid.

- **Duplicates** has two IDs: three invoice rows (131.00) and three
  payment rows (140.00), net **−9.00**. Select **I04** and press **F8**
  to see invoice lines 5 and 6 (40.00 and 41.00) and payment line 5
  (40.00), each shown once. The difference for I04 alone is **41.00**.
  The source view is read-only. Press **Esc** to return to the same
  exception, filter and sort order.
- Missing counterpart contains **I06** (missing payment) and **I08**
  (orphan payment), net **−20.00**. The total for all exceptions stays
  at **−28.98**; the overall net including matched IDs is **−28.97**.
  A filter with no rows is distinct from a zero net. If a filtered amount
  overflows, Studio shows a warning instead of partial or rounded amounts.
- With a visible exception selected, press **F2** and enter
  `{"note":"Check the duplicate invoice"}`. **Esc** cancels;
  **Ctrl+Enter** applies valid JSON as literal Text. Outside the editor,
  **Ctrl+Z** undoes the change. Filtering and sorting never move a note to
  another exception. If a filter hides a selection, select a visible row
  before editing.

Notes are in-memory drafts, not actions or payments. Closing the window
discards them. To cross-check the Duplicates subtotal outside Studio, run
`cargo run --locked --offline -p lensweft-reconciliation --example b02_summary -- --duplicates`
from the repository root.
