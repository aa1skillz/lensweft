# Filter the invoice demo and keep notes attached

Open the [embedded invoice demo](../README.md#try-the-invoice-demo). Press
**F5** to reconcile, then **4** for Exceptions. Click a filter or press **F7**
to cycle through All exceptions, Differences, Duplicates and Missing counterpart.

- In Duplicates, select **I04**. The Lines value **5,6 / 5** means two
  invoices against one payment. The difference is **41.00**.
- Missing counterpart contains **I06** (missing payment) and **I08**
  (orphan payment). Filters only change the rows. The Studio summary for
  all exceptions stays at **−28.98**; the overall net is **−28.97**.
- With a visible exception selected, press **F2** and enter
  `{"note":"Check the duplicate invoice"}`. **Esc** cancels;
  **Ctrl+Enter** applies valid JSON as literal Text. Outside the editor,
  **Ctrl+Z** undoes the change. Filtering and sorting never move a note to
  another exception. If a filter hides a selection, select a visible row
  before editing.

Notes are in-memory drafts, not actions or payments. Closing the window
discards them. For exact subtotals of a selected exception category, run
`cargo run --locked --offline -p lensweft-reconciliation --example b02_summary -- --duplicates`
from the repository root: the two groups contain three invoice rows and three
payment rows, net **−9.00**.
