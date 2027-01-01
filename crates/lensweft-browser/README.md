# BR-B2b · synthetic Edge form harness

**Draft browser harness.** The default build exposes no adapter. The
opt-in Windows `live-note` binary remains outside Studio and workflow actions.
Hosted verification runs the whole flow against synthetic loopback fixtures
in the test build, not in the uploaded executable. The workflow runs the
uploaded executable through four startup refusal checks. Browser TLS stays enabled
and the HTTPS profile is removed by the Job supervisor.

## First-try program

`cargo build -p lensweft-browser --bin live-note --features live-note --release --locked`
builds the Windows executable. Run `live-note PLAN.json` in an interactive
console with a private plan and an authorized test account. The plan is limited
to 64 KiB and has these fields.

| Field | Value |
|---|---|
| `origin`, `pinned_address` | Canonical lowercase HTTPS DNS origin with an explicit port, and the private or shared-range IPv4 pin |
| `user`, `order_id` | User name and decimal order ID as strings |
| `order_text` | Exact visible order reference |
| `pages` | Five root-relative routes in order for login, list, card, note, and editor. The card query includes the matching `id` and `save_lastsearch_values=1` |
| `posts` | Object with exactly two root-relative POST routes, `sign_in` and `save`, each with its exact query |
| `order_field` | Save field name that must occur once with the exact order ID |
| `save_fields`, `save_submit` | Zero to eight additional exact save fields, and the save button name |
| `read_rules` | Objects with `path` and a `query` object. Query values are exact strings or `null` for a plain value |
| `selectors` | CSS strings named `user`, `secret_input`, `sign_in`, `signed_in`, `refused`, `list`, `open_order`, `open_note`, `order`, `note`, `edit`, `editor`, and `save` |
| `signed_in_text`, `refused_text` | Exact text for the two sign-in markers |

The card and note routes require the plan's decimal `id`. For the card,
note, editor and save paths, any query `id` or `order_field` key must
match that ID exactly in both the routes and the read rules.
The `open_order` and `open_note` selectors must each match exactly one link
whose own `href` matches the corresponding page route.
The `order` selector must read `order_text` on the card, note, and editor,
including the note readback after saving. The editor must be a textarea.
The program displays the target, order ID, order reference, and mark before
asking for the exact host name. It reads the password without echo.
A local mismatch stops before intent creation. A paused request with a different
body is refused and the refusal is recorded. After local checks and before
pressing Enter, the program flushes a new intent under the Windows
LocalAppData Known Folder in `Lensweft\live-note`. The intent is keyed by
server host, port and order ID, so copies of the plan share the same intent.
An existing intent must include the exact order reference from the plan.
On restart an unfinished intent triggers read-only reconciliation.
A completed intent returns its recorded result for that server and order.
Only `written` and `present` return a success exit code.
The same folder holds `live-note.log`, with fixed outcome words, timings,
counts and Edge major.

The note must be empty or contain only complete lines in the mark format.
The editor value must agree with the before-read. This is a browser-side
comparison, so an independent writer can still change the server value
between the editor read and POST. The fixture does not establish that a
real server's note form is safe or that its updates are conditional.

The [first hosted run](https://github.com/aa1skillz/lensweft/actions/runs/52984226266)
and the [follow-up run](https://github.com/aa1skillz/lensweft/actions/runs/52985061088)
passed the release build and both test modes. The trusted HTTPS fixture
stopped before submitting with a protocol error in both runs. The decoder
now accepts [Chromium's empty string index](https://github.com/chromium/chromium/blob/main/third_party/blink/renderer/core/inspector/inspector_dom_snapshot_agent.cc#L323)
(`-1`). A [standalone diagnostic](https://github.com/aa1skillz/lensweft/actions/runs/52985804751)
with fixed stage markers passed the same fixture.

## Form protocol and evidence boundary

The test-only caller supplies a loopback `Setup` with fixed page paths and
read rules, exact CSS or role/name targets, and a synchronous intent callback.
The fresh GET uses a page index and a target with optional exact text.
The callback is the caller's durable-write boundary. The fixture uses a stub
and tests refusal. It does not implement a durable store. Only the confirmed
main document may receive input. Scripts remain disabled. DOM focus and
Input events select text, choose a plain option by value and activate the
named submitter. Live snapshot values check non-secret edits. Sign-in
requires a POST and exactly one of the caller's positive and negative
markers. Before username entry the fields and submitter must belong to
one form. After selecting the password field the adapter rechecks the
document, focus, backend ID, password type and form before insertion.
It builds the expected body before inserting the secret and uses the original
submitter's backend node ID when arming the POST. The owned secret,
expected bytes and wire packets are overwritten on drop. The adapter also
takes and wipes parsed POST text and encoded entries where available.
This cannot guarantee erasure of serde scratch buffers, earlier allocations,
queued or unprocessed events, browser memory or the fixture server's copies.

Only simple root-relative forms are supported. Controls must be inside
the form, with no explicit form association anywhere. The expected
urlencoded entries follow tree order, include the chosen submitter and
hidden values, and must include and match every recorded edit. Unsupported
controls, including fields named `_charset_` in any case, fail closed. GET
form entries replace the action query and must match it at the Fetch pause.
A POST must match the media type and exact body, checked against a single
binary entry or protocol text (queried by network ID when available).
The first GET of a press and up to two linked 301–303 GET hops must match
the caller's same-origin read list. Every declared query key must occur
exactly once, with its exact value or an allowed plain value, and no other. Refresh responses
and 307/308 are refused.

The caller-pages fixture exercises an unnamed login submit input, empty
hidden values and decorative descendants. The orders table requires a single
header row, assigns unique names to empty headers, and accepts one filter row
immediately before or after the header. A filter row after the header must
contain a text or search input. Total rows are read as data.

The [first round-four serial run](https://github.com/aa1skillz/lensweft/actions/runs/52972251615)
failed in `get_policy_and_form_query`. The test reused a remembered form
from a prior refusal and hit Changed before reaching the charset check.
The fixture now reloads the page between attempts on different forms.
The [second attempt on the corrected source](https://github.com/aa1skillz/lensweft/actions/runs/52972712918/attempts/2)
passed serially. With default threads, `edge_pipe_orders_and_independent_stop`
returned Stopped while checking for Ambiguous(400). The log shows a full event
queue: a query on many cells brings one DOM event per node. The reader now
drops DOM events, which the session never reads, before the queue.

Use `begin_set` on a fresh read before opening the editor. An existing
mark returns AlreadyThere before intent. `press_set` consumes that check.
Done requires the exact expected text on a fresh GET after the press.
After Enter only an acknowledged refusal proves NotDone. Otherwise an
unverified effect is Unknown and terminates the session. A cleanup error
travels with the outcome. The adapter never retries the press.

**Transport retries are real.** On the [reused connection probe](https://github.com/aa1skillz/lensweft/actions/runs/52969756571)
Edge delivered two POSTs after HTTP 408 and two after the server closed
the reused socket before replying. Both assignments left one note with
the expected value. Fetch admission does not guarantee a single network
delivery. The caller must establish idempotent SET semantics. There is
no create or append API. The before and after reads cannot exclude an
independent writer concurrently setting the same value.

Portable replay checks single use, method, frame, query, redirect status
and identity, missing targets, live value extraction, loss during configure
and cleanup precedence. Windows order tests use an outer 90-second Job and
scan worker output for page, note and password markers. The trusted HTTPS
test is ignored outside its explicit hosted Windows step. That step creates
a short-lived CA and leaf, imports the public root into machine trust,
runs the same flow through an SNI-checking loopback TLS listener, and removes
the trust and keys in a finally block. A completion marker is required even
if the test command exits successfully. Hard cancellation can leave the
root on the disposable VM until teardown. No browser trust override.

## Form review producer results

[Run A](https://github.com/aa1skillz/lensweft/actions/runs/52969936197)
and [run B](https://github.com/aa1skillz/lensweft/actions/runs/52970486894)
tested browser sources at `194412ec3c06b36cc18d2bbc05c2f5b5bffc6698`.
Both passed 46 tests serially and 46 with default threads, plus a separate
trusted HTTPS run. Optional Chrome stayed ignored. Both transport probes
observed two POSTs in each invocation. Swapping the focused submitter or
changing a hidden value in the intent callback produced an acknowledged
refusal with zero writes. Refresh, a third redirect, 401 and 204 returned
Unknown. A swapped password focus produced no sign-in POST.
Linux replay passed 24 tests.

A [parallel failure on the same source](https://github.com/aa1skillz/lensweft/actions/runs/52969941374)
exceeded the eight-second independent Stop assertion (10.4 seconds for
data deletion) and hit OS error 33 reading the killed owner's profile.
The slow part of the Stop was deletion, after an empty Job. What held
the profile file is not known. The Stop test now allows the documented 21
seconds, and the profile scan waits up to ten seconds for a locked file
before it fails. These are synthetic producer tests only.

## Earlier BR-B2b producer results

[Run A](https://github.com/aa1skillz/lensweft/actions/runs/52966421065)
and [run B](https://github.com/aa1skillz/lensweft/actions/runs/52966782634)
used the browser sources at `61532784bd1ddfb5f54103efa01ff011a2749cf6`.
On windows-latest each passed 37 tests serially and 37 with default
parallelism. Chrome and trusted HTTPS were ignored in those invocations.
Both separate trusted HTTPS runs passed, including SNI and the full flow.
The fixture observed one modify POST, zero cancel POSTs and a fresh read
of the run mark on the order. The repeated pass read the mark first.
Timeout, Stop and 307 each produced Unknown without another submission.
Linux replay passed 20 tests.

**Cleanup evidence.** A [serial failure on the same sources](https://github.com/aa1skillz/lensweft/actions/runs/52966417402)
reported Cleanup when closing the last uncertain session after a 307.
That run did not record the failing stage. In the [serial cleanup probe](https://github.com/aa1skillz/lensweft/actions/runs/52967577190)
at `f186e04f`, uncertain and hard owner exit passed 25 times each.
The 100 supervised stops (75 uncertain sessions and 25 recovery sessions)
reached zero Job processes in 0–2 ms. Data deletion took 45–661 ms
(median 98.5 ms). In 75 cases the first attempt reported Windows sharing
violation 32 and deletion succeeded after 1–18 retries. Directory lock and
final profile deletion each took under 1 ms without retries. The original
Cleanup failure did not recur. These measurements cannot identify the
holder or establish the cause of the historical failure.

Job termination retains its five-second limit. After zero processes, data
deletion, directory locking and final profile removal share 15 seconds.
Stop returns when the supervisor reports its result, with a 21-second
outer limit. Failed deletion remains Cleanup and retains a recovery marker.
The probe also passed five profile tests including transient data locking
and recovery after blocked root deletion.

Earlier probes also found [verification uncertainty](https://github.com/aa1skillz/lensweft/actions/runs/52965937970),
[TLS fixture startup delay](https://github.com/aa1skillz/lensweft/actions/runs/52965474716)
and [process snapshot churn](https://github.com/aa1skillz/lensweft/actions/runs/52965481629).
The harness now waits for frame loading to stop before verification,
uses an inline icon, and allows 30 seconds for negative TLS startup and
six seconds to re-enumerate exited processes. The 90-second outer watchdog
is unchanged. No live or independent qualification.

## Before the first browser thread runs

* [Manual proxy rules](https://chromium.googlesource.com/chromium/src/+/main/net/docs/proxy.md)
  and [Edge proxy switches](https://learn.microsoft.com/en-us/deployedge/edge-learnmore-cmdline-options-proxy-settings)
  send traffic to a non-resolving proxy with no DIRECT fallback.
  `--proxy-bypass-list="<-loopback>;scheme://host:port"` subtracts implicit
  local exceptions and permits the one exact tuple. Last match wins.
  This includes IP literals and WebSocket URLs using this proxy stack.
* [Host mapping](https://github.com/chromium/chromium/blob/main/net/base/host_mapping_rules.cc)
  uses the first matching MAP, including the port. EXCLUDE would match
  by host alone. Map the approved endpoint to its pin and everything else
  (including the proxy) to `^NOTFOUND`. See the
  [136 resolver](https://github.com/chromium/chromium/blob/136.0.7103.113/net/dns/mapped_host_resolver.cc)
  and [current resolver](https://github.com/chromium/chromium/blob/main/net/dns/mapped_host_resolver.cc).
  This covers lookups through that resolver, including speculative resolution.
  Prefetch and background or component pages using these network contexts
  get the same switches without a DevTools attachment.
* [Disable QUIC](https://github.com/chromium/chromium/blob/main/components/network_session_configurator/browser/network_session_configurator.cc), background networking, sync, component updates and extensions.
  Force [WebRTC IP handling](https://github.com/chromium/chromium/blob/main/content/public/common/content_switches.cc)
  to [disable_non_proxied_udp](https://chromium.googlesource.com/chromium/src/+/main/components/policy/resources/templates/policy_definitions/WebRtc/WebRtcIPHandling.yaml).
  This restricts UDP. It does not disable the WebRTC implementation.

## Protocol, profile and trust

Outside an armed press, only one pending top-level GET for a fixed route may continue. Fetch fails
other requests before recording the first 64 refusals and counting the rest.
Diagnostics retain only a fixed kind and
same/other origin class. Losing the primary target, renderer or inspector
revokes the Job. Scripts are disabled, service workers bypassed, extra
targets paused and refused, and downloads denied. WebSocket creation
triggers termination on observation.

Edge starts with `--inprivate`. Require one startup page whose context ID
differs from Chromium's [original profile](https://github.com/chromium/chromium/blob/main/chrome/browser/devtools/devtools_browser_context_manager.cc).
Fail closed if the build omits defaultBrowserContextId. Intercept that
page and deny downloads there. The kill test requires the server to receive
session and persistent cookies before killing their owner. It scans the
remaining files for UTF-8 and UTF-16LE marker bytes and queries each Cookies
database on a disposable journal-aware copy for the fixture host. Recovery preserves the marker
until data deletion succeeds. A cleanup failure blocks the next start.
Recovery shares the launch deadline.

Keep major version 136 or later and [cache-only WinVerifyTrust](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/ns-wintrust-wintrust_data).
For the executable signer, a [cached chain check](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-certgetcertificatechain)
refuses explicit revocation. Unknown or offline status permits one worker
call with online retrieval before browser launch. The caller refuses unknown
status or a 10-second timeout. A timed-out Windows call may finish later.
Browser TLS verification stays enabled. The Rust fixture generates a fresh
self-signed certificate for the wrong name, records the pinned SNI, and
requires a certificate error with no application data. For the trusted
order flow, the watchdog parent temporarily adds only the public fixture CA
to `LocalMachine\Root` on a hosted Windows runner and verifies removal
when the worker finishes or fails.

## Unproven

* HSTS, DNS rebinding and trust outside the disposable local fixture.
* OS-wide confinement of native services, alternate resolvers, WebRTC TCP,
  managed overrides and traffic before a WebSocket event.
* Whether Edge actually attempted speculative hints. The trap checks zero
  accepts. Special schemes are refused before dispatch, without invoking
  OS handlers.
* Exited Job members, all profile file opens, other storage types and
  interactive Windows behavior. No live use or independent certification.

## Evidence and negative controls

* Portable tests reject malformed origins, mutations of the exact proxy,
  mapping and transport switches, a wrong frame, method, redirect, URL,
  second admission and leaked request fields. Pipe replay checks the actual
  fail command before the allowed continuation and target refusal.
* The Windows trap control opens a TCP connection without HTTP and requires
  the counter to increment. Escape probes require both a specific refusal
  and zero trap accepts, including queued connections at shutdown.
  Redirect, image, frame and meta refresh have no CSP preventing the probe.
  Popup requires an additional paused page. Attachment download requires
  a download refusal. No timeout counts as a denial.
* The proxy probe disables Fetch and demands a proxy connection error for
  a different port, IPv4, another loopback name and IPv4 at the allowed
  port, bracketed by successful navigations. Removing the subtractive rule
  can still leave the resolver blocking traffic, so zero accepts alone would
  be insufficient.
* Separate local probes disable Fetch to isolate proxy and script behavior.
  A scripts-enabled control must report inline, external, onload and
  javascript-link execution at the server. The disabled run must report none.
  Active worker and socket probes require an arming request. The POST
  redirect fixture reads the exact body before returning 307.
* Race two independent starts. Require distinct roots, inspect all live Job
  command lines, kill one Job without Stop, require a failed pipe read,
  cleanup, sibling navigation and a new working profile. Inject conflicting
  flags separately. Snapshots cannot see exited processes, profile selection
  without flags or all file opens.
## BR-B2a hosted Windows producer evidence

The [earlier run](https://github.com/aa1skillz/lensweft/actions/runs/52957863343)
hung. A [bounded diagnostic](https://github.com/aa1skillz/lensweft/actions/runs/52959622530)
reproduced a blocked accept on a cloned nonblocking listener in both modes.
The old monitor join could then wait forever. The trap now shares one
socket and requires completion within two seconds. Accepted fixture streams
explicitly switch to blocking reads with timeouts. A separate outer Job
per Edge test terminates descendants at the 90-second watchdog deadline
and reports a fixed phase. Profile scans and final lease removal share a
bounded directory lock. The lock never covers browser or trust work.

[Run A](https://github.com/aa1skillz/lensweft/actions/runs/52960209596)
and [run B](https://github.com/aa1skillz/lensweft/actions/runs/52960238713)
used identical browser sources on windows-latest. Each ran serially and
then with the default thread count. All four invocations passed 31 tests
with zero failures. The optional Chrome test stayed ignored. The installed
Edge probes above passed, including SNI with certificate refusal, hard owner
exit, script controls and the independent TCP trap. The intervals
below include worker startup and teardown in seconds. They measure test
duration only. The limits under Unproven still apply.

| PASS | A serial | A default | B serial | B default |
| --- | ---: | ---: | ---: | ---: |
| `fixture::concurrent_edge_sessions_and_recovery` | 5.04 | 9.51 | 7.25 | 16.33 |
| `fixture::cookie_snapshot_distinguishes_uninitialized_present_and_corrupt` | 0.10 | 0.32 | 0.20 | 2.13 |
| `fixture::edge_pipe_orders_and_independent_stop` | 2.73 | 9.50 | 2.55 | 17.98 |
| `fixture::edge_proxy_without_fetch` | 0.98 | 3.21 | 1.01 | 6.89 |
| `fixture::edge_refuses_page_escapes` | 2.98 | 14.88 | 3.04 | 21.61 |
| `fixture::extra_window_paused_before_loopback_request` | 0.71 | 3.63 | 0.65 | 4.35 |
| `fixture::hard_owner_exit_leaves_no_cookie_marker` | 2.64 | 6.69 | 2.76 | 11.95 |
| `fixture::pinned_sni_and_wrong_certificate` | 5.72 | 6.81 | 6.91 | 6.33 |
| `fixture::post_form_and_307_stop_at_proxy` | 1.83 | 4.40 | 3.03 | 5.86 |
| `fixture::scripts_have_four_server_observed_controls` | 3.22 | 6.40 | 3.58 | 8.72 |
| `fixture::socket_and_worker_stop_the_job` | 1.28 | 5.78 | 1.58 | 8.53 |
| `fixture::speculative_links_and_non_network_navigation` | 1.67 | 4.05 | 2.02 | 7.83 |
| `fixture::trap_counts_even_a_connection_without_http` | 0.03 | 0.44 | 0.03 | 0.06 |
| `session::existing_second_tab_closes_the_browser_job` | 1.14 | 3.51 | 1.53 | 8.03 |

## Portable mutation procedure

Change one production occurrence at a time, run the named test and restore
the source before the next change. Require a failed assertion or failed
replay, not a compiler failure.

| Mutation | Expected failing test |
| --- | --- |
| Remove loopback subtraction, replace the catch-all resolver target with loopback, enable QUIC or restore default WebRTC handling, individually | canonical_origin_and_pinned_switches |
| Drop the redirected request check | exact_document_once |
| Continue instead of failing a rejected request, or re-enable scripts | synthetic_pipe_transcript |
| Ignore the socket event or the browser download event | pipe_rejects_download_socket_and_each_worker_kind |

Switch string mutations establish construction only. They cannot measure
actual network behavior or certify a particular Edge build.
