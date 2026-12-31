# BR-B2a · synthetic Edge harness

**Draft, test only. Do not use live.** No production entry point, workflow,
credentials or remote test. Only a fixture bound to IPv4 loopback can open a
Session. The future HTTPS input grammar requires a canonical lowercase ASCII
DNS name, explicit nonzero decimal port and separately confirmed unicast IPv4
pin. It accepts no path, wildcard, user info, IP spelling or IDN. The pin
avoids a DNS lookup and does not change the browser's TLS server name.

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

**Open containment gap.** No OS egress filter or packet capture. These flags
cannot guarantee Edge honors them in every service, under managed policy,
in a separate resolver, native socket, WebRTC TCP path or component process.
An alternate service or system certificate lookup outside the guarded stack
is not proven confined. Job membership bounds lifetime, not networking.
Independent enforcement and observation are needed before live use.

## Protocol and trust

Only the pending top-level GET for a fixed route can continue once. Fetch
fails everything else. Blocked resources are recorded separately so the
synthetic table remains readable. Redirect and unexpected document requests
also interrupt navigation. Diagnostics retain a fixed kind and at most the
parsed host. Page scripts are disabled, service workers bypassed, extra
targets paused and refused, downloads denied. Network.webSocketCreated
stops the Job on observation. It is not a pre-handshake interception API.
The popup test alone enables script on an empty startup document.

Keep major version 136 or later and WinVerifyTrust publisher verification.
Use [cache-only signature verification](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/ns-wintrust-wintrust_data)
and a [cached signer chain check](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-certgetcertificatechain).
Explicit revocation fails even with unknown status elsewhere. A cache miss
can conceal revocation. This checks the executable. Browser TLS validation
remains enabled without certificate exceptions. The HTTP fixture provides
no evidence of server TLS, revocation freshness or server certificate policy.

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
* Race two independent starts. Require distinct roots, inspect all live Job
  command lines, kill one Job without Stop, require a failed pipe read,
  cleanup, sibling navigation and a new working profile. Inject conflicting
  flags separately. Snapshots cannot see exited processes, profile selection
  without flags or all file opens.
* Windows tests are producer probes. No Windows execution or protection
  removal is implied by this list. Record actual runs against their revision.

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
