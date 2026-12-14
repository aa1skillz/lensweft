using System.IO.MemoryMappedFiles;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Text.Json.Serialization;

static void Check(bool ok, string name)
{
    if (!ok) throw new InvalidDataException(name);
    Console.Error.WriteLine($"PASS {name}");
}

const int main = 71234567, edit = 81234567;
using var map = MemoryMappedFile.CreateNew(null, ChildTimings.MapSize);
// One synthetic run clock for all three views, the guard, delivery and query.
long us = 0;
long Clock() => ++us;
using var supervisor = new ChildTimings(map, create: true, Clock);
using var worker = new ChildTimings(map, create: false, Clock);
using var fixture = new ChildTimings(map, create: false, Clock);
var trace = worker.Controls;
var log = new WindowEventLog(main, true);
int? Alias(long h) => log.Alias(h);
Check(!trace.Enabled && worker.BeginSetValue(5, SetValueField.EmployeeId) == -1 &&
    new WindowEventLog(main).NeedsTopLevelCheck(WindowEventKind.Foreground), "default off");
Check(!log.NeedsTopLevelCheck(WindowEventKind.Foreground) &&
    log.NeedsTopLevelCheck(WindowEventKind.Create) && log.NeedsTopLevelCheck(WindowEventKind.Show) &&
    log.NeedsTopLevelCheck(WindowEventKind.Hide), "only foreground includes child windows");
supervisor.Controls.Enable();
Check(trace.Enabled && fixture.Controls.Enabled && supervisor.Controls.Project(Alias).Incomplete, "empty map");

void Mark(ControlChange change, int generation) =>
    fixture.Controls.Mark(FixturePart.Amount, change, generation, edit);
Mark(ControlChange.Created, 1);
Mark(ControlChange.Destroyed, 1);
long delivery = supervisor.ElapsedUs();
Mark(ControlChange.Created, 2);
log.Record(WindowEventKind.Foreground, edit, delivery, h =>
    new(h, supervisor.ElapsedUs(), true, true, main, RawLinkKind.Fixture, 0, RawLinkKind.None));
Mark(ControlChange.Destroyed, 2);
log.Close();

var context = new DiagnosticContext();
bool rpc = args is ["--rpc"];
var samples = new Queue<nint>(Enumerable.Repeat<nint>(main, rpc ? 8 : 5).Append(edit).Append(main));
var guard = new ForegroundGuard(samples.Dequeue, _ => 42, worker.ElapsedUs);
for (int item = 1; item <= 6; item++)
{
    context.Ordinal = item;
    foreach (var field in Enum.GetValues<SetValueField>())
        worker.EndSetValue(worker.BeginSetValue(item, field));
    trace.Readback(item, returned: false);
    int faults = rpc ? Math.Max(0, item - 4) : 0;
    try
    {
        UiaObservation.Read(() =>
        {
            guard.Check(main, 42, ResolvePoint.BeforeReadback, context, trace);
            if (faults-- > 0) throw new COMException("synthetic", unchecked((int)0x80010100));
            return true;
        }, attempt => trace.Retry(item, attempt));
    }
    catch (InvalidOperationException) when (item == 6 && context.Foreground != null) { break; }
    trace.Readback(item, returned: true);
}

var controls = supervisor.Controls.Project(Alias);
var setters = supervisor.ReadSetValueMarks();
var capture = log.Report(CaptureStatus.Captured, true);
var last = controls.Readbacks[5];
Check(rpc ? controls.Readbacks[4].Retries is [{ Attempt: 2, Matched: true }] &&
    last.Matched == true && last.Retries is [{ Attempt: 2, Matched: true }, { Attempt: 3, Matched: false }] :
    controls.Readbacks.All(row => row.Retries.Count == 0), "only observed read-only RPC retries open slots");
Check(samples.Count == 0 && context.Foreground is { Refused.Relation: ForegroundRelation.OtherFixtureWindow,
    Recheck.Relation: ForegroundRelation.ExpectedWindow } && controls.Readbacks.Count == 6 &&
    controls.Readbacks[4] is { Matched: true, ReturnUs: not null } &&
    last.ReturnUs == null && (rpc ? last.Retries[^1].Matched : last.Matched) == false &&
    (rpc ? last.Retries[^1].SampleUs : last.SampleUs) == context.Foreground.Refused.ElapsedUs && controls.Incomplete &&
    !controls.WorkerTruncated && setters.Count == 18, "exact refusal persists after a matching recheck");

var json = JsonSerializer.Serialize(new
{
    Quiescent = true, Failure = new { Ordinal = 6 }, WorkerDiagnosticStatus = "read_after_join",
    WorkerDiagnostics = new[] { new { Role = "worker", Failure = new
        { context.Ordinal, Phase = "uia_resolve", Reason = "foreground_mismatch", context.Foreground } } },
    WindowEvents = new { Capture = capture, Controls = controls, SetValue = setters, SetValueStatus = "read_after_join" }
}, new JsonSerializerOptions
{
    PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
    Converters = { new JsonStringEnumConverter(JsonNamingPolicy.SnakeCaseLower) },
});
Check(!json.Contains(main.ToString()) && !json.Contains(edit.ToString()), "no raw handles");
Check(supervisor.Controls.Project(_ => null).Marks.All(m => m.Alias == null), "missing aliases stay null");

trace.Guard(6, worker.ElapsedUs(), true);
Check(trace.Project(Alias).WorkerTruncated &&
    JsonSerializer.Serialize(trace.Project(Alias).Readbacks) == JsonSerializer.Serialize(controls.Readbacks),
    "repeated observation cannot replace the first sample");
foreach (var invalid in new[] { "refused", "skipped", "duplicate", "returned", "overflow" })
{
    using var probe = new ChildTimings(MemoryMappedFile.CreateNew(null, ChildTimings.MapSize), true, Clock);
    var t = probe.Controls;
    t.Enable();
    t.Readback(1, false);
    t.Guard(1, Clock(), invalid != "refused");
    if (invalid == "returned") t.Readback(1, true);
    if (invalid == "duplicate") t.Retry(1, 2);
    t.Retry(1, invalid switch { "skipped" => 3, "overflow" => 4, _ => 2 });
    var report = t.Project(Alias);
    Check(report.WorkerTruncated && report.Readbacks.Single().Retries.Count == (invalid == "duplicate" ? 1 : 0),
        $"reject {invalid} retry");
}
using var extra = new ChildTimings(MemoryMappedFile.CreateNew(null, ChildTimings.MapSize), create: true, Clock);
extra.Controls.Enable();
extra.BeginSetValue(6, SetValueField.EmployeeId);
Check(extra.ReadSetValueMarks().Single() is { Ordinal: 6, ReturnUs: null }, "interrupted setter");
extra.Controls.Readback(7, false);
Check(extra.Controls.Project(Alias) is { WorkerTruncated: true, Readbacks.Count: 0 },
    "ordinal seven reports loss without wrapping");
Check(worker.BeginSetValue(7, SetValueField.EmployeeId) == -1 &&
    worker.BeginSetValue(6, SetValueField.Receipt) == -1 && supervisor.ReadSetValueMarks().SequenceEqual(setters),
    "saturation and duplicate setters preserve earlier entries");
for (int i = 0; i < 65; i++) Mark(ControlChange.GotFocus, 2);
Check(trace.Project(Alias) is { MarksTruncated: true, Marks.Count: 64 }, "bounded control marks");
var full = new WindowEventLog(main);
for (int i = 0; i <= WindowEventLog.MaxEvents; i++) full.Record(WindowEventKind.Foreground, main, i + 1, null);
for (int i = 1; i <= WindowEventLog.MaxAliases; i++) full.Record(WindowEventKind.Foreground, i, 100 + i, null);
Check(full.Report(CaptureStatus.Captured, true) is { Truncated: true, DroppedAliasEvents: 1, DroppedEvents: > 0 },
    "event and alias saturation");
var aliases = new WindowEventLog(main, true);
for (int i = 1; i <= WindowEventLog.MaxAliases; i++) aliases.Alias(i, preexisting: true);
Check(aliases.Report(CaptureStatus.Captured, true).Truncated, "alias loss outside a callback");
Console.WriteLine(json);

// Only the worker's failure sink is substituted. No Windows provider or native calls.
enum UiaReason { ForegroundMismatch }
sealed class DiagnosticContext
{
    public int Ordinal { get; set; }
    public ForegroundFailure? Foreground { get; set; }
    public void Require(bool ok, UiaReason reason)
    {
        if (!ok) throw new InvalidOperationException(reason.ToString());
    }
}
