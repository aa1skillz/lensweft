using System.Diagnostics;
using System.IO;
using System.IO.MemoryMappedFiles;
using System.Runtime.InteropServices;
using System.Text.Json;

static class DiagnosticRegressions
{
    public static void Run(string output)
    {
        Directory.CreateDirectory(output);
        // Exercise real Adapter guards against synthetic WinForms providers, then
        // require zero saves and a durable unresolved intent. No desktop scraping.
        foreach (var (fault, reason) in new[] {
            ("root-name", UiaReason.RootNameMismatch), ("field-ambiguous", UiaReason.FieldAmbiguous),
            ("field-missing", UiaReason.FieldSetMismatch), ("disabled", UiaReason.ControlDisabled),
            ("password", UiaReason.ControlPassword), ("read-only", UiaReason.FieldReadOnly),
            ("save-missing", UiaReason.SaveMissing), ("save-ambiguous", UiaReason.SaveAmbiguous),
        })
        {
            var lab = new Lab(true, 1, output);
            lab.Execute($"diagnostic-{fault}", () => lab.RejectDiagnosticFault(fault, reason));
        }
        CheckPreAckFailure(output, 1);
        CheckPreAckFailure(output, 6);
        ContractTests();
        ForegroundTests();
        ForegroundWindowTests();
        WindowLogTests();
        WindowControls(output);
        ArmUnitTests();
        StartupOwnerTests();
        ArmControls(output);
        AdmissionUnitTests();
        AdmissionControls(output);
        DefaultOneItemTests(output);
        Console.WriteLine("PASS foreground diagnostics: first-sample refusal, transient recheck, owner classes, bounded fixture lifecycle");
        Console.WriteLine("PASS window-event controls: baseline, secondary owned form, main handle recreation; bounds, redaction and hook teardown");
        Console.WriteLine("PASS startup owner observation: closed classes, bounded ancestry with PID-reuse guard, redacted report");
        Console.WriteLine("PASS foreground admission (injected observations, NOT native proof): exact match admits once; no/null, other same-process window, other process and unavailable owner leave no intent, SetValue or dispatch; later loss still refused by the worker guard");
        Console.WriteLine("PASS --default-one-item (real CLI parse and scenario sequencing, injected observations, NOT native proof): incompatible modes rejected; PASS, INCONCLUSIVE and FAIL end after the first scenario with unchanged exit codes; plain runs keep their follow-ons");
        Console.WriteLine("PASS arm-one-item controls (injected, not native proof): qualified admission, wrong/no foreground, timeout, hook unavailable");
        Console.WriteLine("PASS diagnostic regressions: 8 native guard refusals, protocol isolation, sanitization and bounded observation retries");
    }

    static void CheckPreAckFailure(string output, int count)
    {
        const string scenario = "diagnostic-expected-supervisor-failure";
        var failed = new Lab(true, count, output);
        try { failed.Execute(scenario, failed.FailDiagnosticWorker); }
        catch (IOException)
        {
            // Read this run only. A stale exported summary cannot prove this failure.
            try
            {
                using var summary = failed.ReadPreAckSummary(scenario);
                CheckPreAckEvidence(summary.RootElement, count, failed.PreAckExitCode);
                return;
            }
            catch { Console.Error.WriteLine("pre_ack_evidence=missing_or_inconsistent"); }
            throw;
        }
        throw new InvalidDataException("Expected pre-ACK supervisor failure.");
    }

    static void CheckPreAckEvidence(JsonElement root, int count, int? exitCode)
    {
        var fault = root.GetProperty("failure");
        Check(root.GetProperty("status").GetString() == "fail");
        Check(root.GetProperty("count").GetInt32() == count && root.GetProperty("acknowledged").GetInt32() == count - 1);
        Check(fault.GetProperty("stage").GetString() == "wait_ack" && fault.GetProperty("ordinal").GetInt32() == count);
        Check(fault.GetProperty("type").GetString() == "IOException" && fault.GetProperty("hresult").GetString() == "0x80131620");
        Check(fault.GetProperty("deadline").ValueKind == JsonValueKind.Null);
        if (exitCode == null)
        {
            Console.Error.WriteLine("pre_ack_worker_exit=unavailable");
            throw new InvalidDataException("Missing pre-cleanup worker exit evidence.");
        }
        Check(exitCode == (count == 1 ? 1 : 5));
        Check(root.GetProperty("quiescent").GetBoolean());
        if (!root.TryGetProperty("worker_diagnostic_status", out var status) || status.GetString() != "read_after_join" ||
            !root.TryGetProperty("worker_diagnostics", out var workers) ||
            workers.ValueKind != JsonValueKind.Array || workers.GetArrayLength() != 1 ||
            workers[0].GetProperty("role").GetString() != "worker" ||
            !workers[0].TryGetProperty("failure", out var detail) || detail.ValueKind != JsonValueKind.Object ||
            !detail.TryGetProperty("phase", out var phase) || phase.ValueKind != JsonValueKind.String)
        {
            Console.Error.WriteLine($"pre_ack_worker_exit={exitCode} pre_ack_worker_phase=unavailable");
            throw new InvalidDataException("Missing joined worker phase evidence.");
        }
        Check(detail.GetProperty("ordinal").GetInt32() == count && phase.GetString() == "uia_resolve");
        Check(detail.GetProperty("reason").GetString() == (count == 1 ? "root_name_mismatch" : "window_handle_mismatch"));
        Check(detail.GetProperty("type").GetString() == (count == 1 ? "invalid_operation_exception" : "scope_exception"));
        if (count == 1) Check(detail.GetProperty("hresult").GetString() == "0x80131509");
        var target = root.GetProperty("partial_reconciliation");
        Check(target.GetProperty("intents").GetInt32() == count && target.GetProperty("rows").GetInt32() == count - 1);
        Check(target.GetProperty("verified").GetInt32() == count - 1 && target.GetProperty("duplicates").GetInt32() == 0);
        Check(target.GetProperty("unexpected_rows").GetInt32() == 0 &&
            target.GetProperty("attention_by_reason").GetProperty("absent").GetInt32() == 1);
        var lifecycle = root.GetProperty("activation").GetProperty("fixture").GetProperty("events");
        Check(lifecycle.EnumerateArray().Any(e => e.GetProperty("event").GetString() == "shown_ready" &&
            e.GetProperty("elapsed_us").GetInt64() > 0));
        Console.WriteLine($"PASS synthetic pre-ACK ordinal={count} worker_exit={exitCode} phase=uia_resolve");
    }

    static void Check(bool condition)
    {
        if (!condition) throw new InvalidDataException("Diagnostic regression failed.");
    }

    static JsonElement Summary(string output, string scenario)
    {
        using var document = JsonDocument.Parse(File.ReadAllText(Path.Combine(output, $"{scenario}-1.json")));
        return document.RootElement.Clone();
    }

    static IEnumerable<JsonElement> Items(JsonElement array) => array.EnumerateArray();

    static int Count(JsonElement summary, string eventName) => Items(summary.GetProperty("activation").GetProperty("fixture")
        .GetProperty("events")).Count(e => e.GetProperty("event").GetString() == eventName);

    static JsonElement CapturedEvents(JsonElement summary)
    {
        var window = summary.GetProperty("window_events");
        var capture = window.GetProperty("capture");
        Check(summary.GetProperty("schema").GetInt32() == 4);
        Check(capture.GetProperty("status").GetString() == "captured" && capture.GetProperty("hooks_released").GetBoolean());
        Check(window.GetProperty("set_value_status").GetString() == "read_after_join");
        string text = window.GetRawText();
        // Closed enums, per-run aliases and run-clock microseconds only.
        Check(!text.Contains("hwnd", StringComparison.OrdinalIgnoreCase) && !text.Contains("pid", StringComparison.OrdinalIgnoreCase) &&
            !text.Contains("title", StringComparison.OrdinalIgnoreCase));
        foreach (var e in Items(capture.GetProperty("events")))
            Check(e.GetProperty("observed_us").GetInt64() > 0 && e.GetProperty("alias").GetInt32() is >= 0 and < WindowEventLog.MaxAliases);
        return capture.GetProperty("events");
    }

    // Handle lifecycle strictly before a run-clock cutoff. The fixture may close normally
    // after the worker finishes; that teardown is outside the SetValue sequence.
    static int CountBefore(JsonElement summary, string eventName, long cutoffUs) => Items(summary.GetProperty("activation")
        .GetProperty("fixture").GetProperty("events")).Count(e => e.GetProperty("event").GetString() == eventName &&
        e.GetProperty("elapsed_us").GetInt64() <= cutoffUs);

    static bool HasBefore(JsonElement events, string kind, Func<int, bool> alias, long cutoffUs) =>
        Items(events).Any(e => e.GetProperty("kind").GetString() == kind && alias(e.GetProperty("alias").GetInt32()) &&
            e.GetProperty("observed_us").GetInt64() <= cutoffUs);

    static long LastReturn(JsonElement summary) => Items(summary.GetProperty("window_events").GetProperty("set_value"))
        .Max(m => m.GetProperty("return_us").GetInt64());

    static bool Has(JsonElement events, string kind, Func<int, bool> alias) =>
        Items(events).Any(e => e.GetProperty("kind").GetString() == kind && alias(e.GetProperty("alias").GetInt32()));

    static void WorkerFailureIs(JsonElement summary, string reason, string phase)
    {
        var failure = summary.GetProperty("worker_diagnostics")[0].GetProperty("failure");
        Check(failure.GetProperty("reason").GetString() == reason && failure.GetProperty("ordinal").GetInt32() == 1 &&
            failure.GetProperty("phase").GetString() == phase &&
            failure.GetProperty("type").GetString() == "scope_exception");
    }

    // Hosted event-signature controls. Injected fixture behavior distinguishes the
    // three shapes the native failure could take; none reproduces the native cause.
    static void WindowControls(string output)
    {
        // (c) unchanged normal three-SetValue baseline: no main-handle churn.
        var baseline = new Lab(true, 1, output);
        baseline.Execute("window-control-baseline", () => baseline.Run());
        var plain = Summary(output, "window-control-baseline");
        StartupOwnerReport(plain);
        var plainEvents = CapturedEvents(plain);
        long plainEnd = LastReturn(plain);
        Check(!HasBefore(plainEvents, "destroy", alias => alias == 0, plainEnd));
        Check(CountBefore(plain, "handle_created", plainEnd) == 1 && CountBefore(plain, "handle_destroyed", plainEnd) == 0);
        var marks = Items(plain.GetProperty("window_events").GetProperty("set_value")).ToArray();
        Check(marks.Length == 3 && marks.All(m => m.GetProperty("ordinal").GetInt32() == 1));
        Check(marks.Select(m => m.GetProperty("field").GetString()).SequenceEqual(["employee_id", "amount", "receipt"]));
        for (int i = 0; i < marks.Length; i++)
        {
            long start = marks[i].GetProperty("start_us").GetInt64(), returned = marks[i].GetProperty("return_us").GetInt64();
            Check(start > 0 && returned >= start && (i == 0 || start >= marks[i - 1].GetProperty("return_us").GetInt64()));
        }

        // (a) visible owned secondary form while the main handle is untouched. The
        // third SetValue returned; the next guard resolve refuses as ambiguous.
        var secondary = new Lab(true, 1, output);
        secondary.Execute("window-control-secondary", () => secondary.RejectWindowControl("window-secondary"));
        var second = Summary(output, "window-control-secondary");
        var secondEvents = CapturedEvents(second);
        Check(Has(secondEvents, "create", alias => alias != 0) || Has(secondEvents, "show", alias => alias != 0));
        long secondEnd = LastReturn(second);
        Check(!HasBefore(secondEvents, "destroy", alias => alias == 0, secondEnd));
        Check(CountBefore(second, "handle_created", secondEnd) == 1 && CountBefore(second, "handle_destroyed", secondEnd) == 0);
        WorkerFailureIs(second, "window_ambiguous", "uia_resolve");
        var secondMarks = Items(second.GetProperty("window_events").GetProperty("set_value")).ToArray();
        Check(secondMarks.Length == 3 && secondMarks.All(m => m.GetProperty("return_us").GetInt64() > 0));

        // (b) explicit main handle recreation, before dispatch: the old alias is
        // destroyed, a new top-level appears, the worker refuses on its bound HWND.
        var recreate = new Lab(true, 1, output);
        recreate.Execute("window-control-recreate", () => recreate.RejectWindowControl("window-recreate"));
        var recreated = Summary(output, "window-control-recreate");
        var recreatedEvents = CapturedEvents(recreated);
        Check(Has(recreatedEvents, "destroy", alias => alias == 0) && Has(recreatedEvents, "create", alias => alias != 0));
        Check(Count(recreated, "handle_created") == 2 && Count(recreated, "handle_destroyed") == 1);
        WorkerFailureIs(recreated, "window_handle_mismatch", "uia_resolve");
        Check(Items(recreated.GetProperty("window_events").GetProperty("set_value")).Count() == 0);
        // A destroyed handle carries no relationships.
        foreach (var e in Items(recreatedEvents).Where(e => e.GetProperty("kind").GetString() == "destroy"))
            Check(e.GetProperty("lookup").ValueKind == JsonValueKind.Null);
    }

    // Refusal despite restoration: the first sample decides; the snapshot is taken only
    // afterwards, covers fixture-owned handles only, and never throws into the guard.
    static void ForegroundWindowTests()
    {
        const nint expected = 1;
        const uint target = 1;
        foreach (var (first, second, refusedSnapshot, recheckSnapshot, equal) in new (nint, nint, bool, bool, bool)[] {
            (2, 1, true, false, false),  // fixture window refused, expected restored on recheck
            (2, 2, true, true, true),    // same other fixture window twice
            (2, 4, true, true, false),   // two different other fixture windows
            (3, 3, false, false, true),  // another process: no lookup of its handle
        })
        {
            var order = new List<string>();
            var samples = new Queue<nint>([first, second]);
            long clock = 10;
            var guard = new ForegroundGuard(() => { order.Add("read"); return samples.Dequeue(); },
                handle => { order.Add("owner"); return handle == 3 ? 9u : target; }, () => clock++,
                (handle, pid) => { order.Add("lookup"); return new(handle, clock++, true, true, handle, RawLinkKind.Fixture, 0, RawLinkKind.None); });
            var context = new DiagnosticContext { Ordinal = 1, Phase = WorkerPhase.UiaResolve };
            WorkerFailure? failure = null;
            try { guard.Check(expected, target, ResolvePoint.BeforeReadback, context); }
            catch (InvalidOperationException ex) { failure = context.Capture(ex); }
            Check(failure is { Reason: UiaReason.ForegroundMismatch, Hresult: "0x80131509" });
            Check(order.Take(2).All(o => o == "read") && order.IndexOf("lookup") > order.LastIndexOf("owner"));
            var windows = failure!.Foreground!.Windows!;
            Check(windows.Expected.Hwnd == expected && (windows.Refused != null) == refusedSnapshot &&
                (windows.Recheck != null) == recheckSnapshot && windows.RefusedEqualsRecheck == equal);
            Check(windows.Expected.LookupUs < (windows.Refused?.LookupUs ?? long.MaxValue) || !refusedSnapshot);
            string token = Guid.NewGuid().ToString("N");
            using var supervisor = new WorkerDiagnostic(token, create: true);
            using var worker = new WorkerDiagnostic(token);
            worker.Write(failure);
            Check(supervisor.Read() == failure);
            // The raw handles never serialize.
            Check(!JsonSerializer.Serialize(failure).Contains("Windows"));
        }

        // A lookup failure drops only the snapshot; the refusal and foreground detail remain.
        var failing = new ForegroundGuard(() => 2, _ => target, () => 10, (_, _) => throw new InvalidDataException());
        var ctx = new DiagnosticContext();
        try { failing.Check(expected, target, ResolvePoint.BeforeSet, ctx); }
        catch (InvalidOperationException) { }
        Check(ctx.Foreground is { Windows: null, Refused.Relation: ForegroundRelation.OtherFixtureWindow });

        // A malformed lookup section is dropped without discarding the diagnostic.
        var good = new DiagnosticContext { Ordinal = 1, Phase = WorkerPhase.UiaResolve };
        var sample = new ForegroundGuard(() => 2, _ => target, () => 10, (h, _) => new(h, 11, true, true, h, RawLinkKind.Fixture, 0, RawLinkKind.None));
        try { sample.Check(expected, target, ResolvePoint.BeforeSet, good); } catch (InvalidOperationException ex) { good.Capture(ex); }
        string mapToken = Guid.NewGuid().ToString("N");
        using var reader = new WorkerDiagnostic(mapToken, create: true);
        using var writer = new WorkerDiagnostic(mapToken);
        writer.Write(good.Capture(new InvalidOperationException()));
        Check(reader.Read()?.Foreground?.Windows != null);
        using var raw = MemoryMappedFile.OpenExisting($"Local\\Lensweft-{mapToken}-diagnostic");
        using var view = raw.CreateViewAccessor();
        view.Write(64 + 36, 0x7f); // undefined link kind in the expected slot
        var degraded = reader.Read();
        Check(degraded is { Reason: UiaReason.ForegroundMismatch } && degraded.Foreground!.Windows == null);
    }

    // Only an observed exact match with the bound HWND qualifies. Post-arm focus loss is
    // still refused by the unchanged strict guard: the arm admits nothing by itself.
    static readonly string[] OwnerNames = ["none", "fixture", "worker", "supervisor_self", "console_window", "supervisor_ancestor", "other", "unavailable"];

    // Hosted runners cannot reproduce a foreground-lock denial, so the live report is
    // checked for shape and redaction only; the mapping is proven by injected lookups.
    static void StartupOwnerReport(JsonElement summary)
    {
        var owner = summary.GetProperty("activation").GetProperty("startup_owner");
        foreach (var point in new[] { "launch", "after_ready", "before_dispatch" })
        {
            var sample = owner.GetProperty(point);
            Check(sample.GetProperty("elapsed_us").GetInt64() >= 0 && OwnerNames.Contains(sample.GetProperty("owner").GetString()));
        }
        var context = owner.GetProperty("context");
        Check(context.GetProperty("ancestor_count").GetInt32() is >= 0 and <= StartupOwner.MaxAncestors);
        string text = owner.GetRawText();
        Check(!text.Contains("hwnd", StringComparison.OrdinalIgnoreCase) && !text.Contains("pid", StringComparison.OrdinalIgnoreCase) &&
            !text.Contains(".exe", StringComparison.OrdinalIgnoreCase));
    }

    static void StartupOwnerTests()
    {
        const nint console = 10, fixtureWindow = 11, terminal = 12, stranger = 13, mine = 14, helper = 15, gone = 16;
        const uint fixturePid = 100, workerPid = 101, selfPid = 102, terminalPid = 103, otherPid = 104;
        uint? Owner(nint w) => w switch
        {
            fixtureWindow => fixturePid, terminal => terminalPid, stranger => otherPid, mine => selfPid, helper => workerPid,
            console => selfPid, _ => null,
        };
        var chain = new HashSet<uint> { terminalPid };
        ForegroundOwner Of(nint w) => StartupOwner.Classify(w, console, Owner, selfPid, fixturePid, workerPid, chain);
        Check(Of(0) == ForegroundOwner.None);
        Check(Of(console) == ForegroundOwner.ConsoleWindow);
        Check(Of(fixtureWindow) == ForegroundOwner.Fixture);
        Check(Of(helper) == ForegroundOwner.Worker);
        Check(Of(mine) == ForegroundOwner.SupervisorSelf);
        Check(Of(terminal) == ForegroundOwner.SupervisorAncestor);
        Check(Of(stranger) == ForegroundOwner.Other);
        Check(Of(gone) == ForegroundOwner.Unavailable);
        // Before the fixture exists nothing can classify as the fixture.
        Check(StartupOwner.Classify(fixtureWindow, console, Owner, selfPid, null, null, chain) == ForegroundOwner.Other);
        // Ancestry: a terminal chain is found; a reused PID (parent younger than child) ends the walk.
        var parents = new Dictionary<uint, uint> { [selfPid] = 50, [50] = terminalPid, [terminalPid] = 1 };
        var t0 = new DateTime(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc);
        DateTime? Started(uint pid) => pid switch { selfPid => t0.AddMinutes(3), 50 => t0.AddMinutes(2), terminalPid => t0.AddMinutes(1), _ => t0 };
        var found = StartupOwner.Ancestors(selfPid, p => parents.TryGetValue(p, out var q) ? q : null, Started);
        Check(found.SetEquals([50u, terminalPid, 1u]));
        DateTime? Reused(uint pid) => pid == 50 ? t0.AddMinutes(9) : Started(pid);
        Check(StartupOwner.Ancestors(selfPid, p => parents.TryGetValue(p, out var q) ? q : null, Reused).Count == 0);
        Check(StartupOwner.Ancestors(selfPid, p => parents.TryGetValue(p, out var q) ? q : null, _ => null).Count == 0);
        var loop = StartupOwner.Ancestors(selfPid, p => p == selfPid ? 7u : 7, _ => t0.AddMinutes(1));
        Check(loop.Count <= StartupOwner.MaxAncestors);
        Check(StartupOwner.Ancestors(selfPid, p => p + 1000, p => t0.AddMinutes(-p)).Count <= StartupOwner.MaxAncestors);
    }

    static void ArmUnitTests()
    {
        foreach (var relation in Enum.GetValues<ForegroundRelation>())
            Check(ArmDecision.Qualifies(relation) == (relation == ForegroundRelation.ExpectedWindow));
        const nint expected = 1;
        const uint target = 1;
        Check(ForegroundGuard.Classify(expected, expected, target, _ => target) == ForegroundRelation.ExpectedWindow);
        Check(ForegroundGuard.Classify(0, expected, target, _ => target) == ForegroundRelation.NoForeground);
        Check(ForegroundGuard.Classify(2, expected, target, _ => target) == ForegroundRelation.OtherFixtureWindow);
        Check(ForegroundGuard.Classify(3, expected, target, _ => 9) == ForegroundRelation.OtherProcess);
        Check(ForegroundGuard.Classify(4, expected, target, _ => null) == ForegroundRelation.OwnerUnavailable);
        Check(ForegroundGuard.Classify(1, 0, target, _ => target) == ForegroundRelation.UnboundWindow);
        var timings = new ChildTimings(Guid.NewGuid().ToString("N"), create: true);
        using (timings)
        {
            Check(timings.ReadArm() is { EnabledUs: null, ClickUs: null, DisabledInjections: 0 });
            timings.RecordArmDisabledInjection();
            Check(timings.RecordArmClick(7) && !timings.RecordArmClick(9)); // one click only
            Check(timings.ReadArm() is { ClickUs: > 0, ClickForeground: 7, DisabledInjections: 1 });
        }
        // After a qualifying click, the first non-matching guard sample still refuses; no grace.
        var samples = new Queue<nint>([expected, 2]);
        var guard = new ForegroundGuard(samples.Dequeue, _ => target, () => 5);
        var context = new DiagnosticContext();
        guard.Check(expected, target, ResolvePoint.BeforeSet, context);
        try { guard.Check(expected, target, ResolvePoint.BeforeReadback, context); throw new InvalidDataException("No refusal."); }
        catch (InvalidOperationException) { Check(samples.Count == 0 && context.Reason == UiaReason.ForegroundMismatch); }
    }

    static JsonElement ArmSummary(string output, string scenario) => Summary(output, scenario);

    static void ExpectArmInconclusive(string output, string scenario, ArmOptions options, ArmReason reason)
    {
        var lab = new Lab(true, 1, output);
        lab.UseArm(options);
        bool refused = false;
        try { lab.Execute(scenario, () => lab.Run()); }
        catch (ArmInconclusive ex) { refused = ex.Reason == reason; }
        Check(refused);
        var summary = ArmSummary(output, scenario);
        var arm = summary.GetProperty("arm");
        Check(summary.GetProperty("status").GetString() == "inconclusive" && summary.GetProperty("quiescent").GetBoolean());
        Check(arm.GetProperty("mode").GetString() == "injected_control" && arm.GetProperty("outcome").GetString() == "inconclusive" &&
            !arm.GetProperty("qualified").GetBoolean());
        Check(arm.GetProperty("reason").GetString() == JsonNamingPolicy.SnakeCaseLower.ConvertName(reason.ToString()));
        // No dispatch: no SetValue, and the worker never recorded a failure or a request.
        Check(summary.GetProperty("window_events").GetProperty("set_value").GetArrayLength() == 0);
        // No durable intent and no target row.
        var (rows, intentCreated) = lab.ZeroEffectEvidence();
        Check(rows == 0 && !intentCreated);
    }

    static void ArmControls(string output)
    {
        // Qualifying click: one admission. A click on the still-disabled button is ignored first.
        var qualified = new Lab(true, 1, output);
        qualified.UseArm(new ArmOptions(ArmMode.InjectedControl, ProbeDisabled: true));
        qualified.Execute("arm-control-qualified", () => qualified.Run());
        var ok = ArmSummary(output, "arm-control-qualified");
        var arm = ok.GetProperty("arm");
        Check(ok.GetProperty("status").GetString() == "pass" && arm.GetProperty("outcome").GetString() == "qualified" &&
            arm.GetProperty("reason").GetString() == "qualified" && arm.GetProperty("relation").GetString() == "expected_window");
        long hooks = arm.GetProperty("hooks_ready_us").GetInt64(), binding = arm.GetProperty("binding_ready_us").GetInt64();
        long enabled = arm.GetProperty("enabled_us").GetInt64(), click = arm.GetProperty("click_us").GetInt64();
        Check(arm.GetProperty("disabled_injections").GetInt32() == 1);
        Check(hooks > 0 && binding >= hooks && enabled >= binding && click >= enabled);
        Check(Items(ok.GetProperty("window_events").GetProperty("set_value")).Count() == 3);

        // Wrong or no foreground at the click, no click before the budget, hook unavailable.
        ExpectArmInconclusive(output, "arm-control-no-foreground", new(ArmMode.InjectedControl, Fault: "no-foreground"), ArmReason.NotMatching);
        Check(ArmSummary(output, "arm-control-no-foreground").GetProperty("arm").GetProperty("relation").GetString() == "no_foreground");
        ExpectArmInconclusive(output, "arm-control-other-process", new(ArmMode.InjectedControl, Fault: "other-process"), ArmReason.NotMatching);
        Check(ArmSummary(output, "arm-control-other-process").GetProperty("arm").GetProperty("relation").GetString() is "other_process" or "owner_unavailable");
        ExpectArmInconclusive(output, "arm-control-timeout", new(ArmMode.InjectedControl, NoClick: true, WaitCapMs: 300), ArmReason.ArmTimeout);
        var timeout = ArmSummary(output, "arm-control-timeout").GetProperty("arm");
        Check(timeout.GetProperty("enabled_us").GetInt64() > 0 && timeout.GetProperty("click_us").ValueKind == JsonValueKind.Null);
        // Hooks unavailable: the button is never enabled.
        ExpectArmInconclusive(output, "arm-control-no-hook", new(ArmMode.InjectedControl, SuppressCapture: true), ArmReason.HookUnavailable);
        var noHook = ArmSummary(output, "arm-control-no-hook").GetProperty("arm");
        Check(noHook.GetProperty("enabled_us").ValueKind == JsonValueKind.Null && noHook.GetProperty("disabled_injections").GetInt32() == 0);
    }

    static bool Throws<T>(Action action) where T : Exception
    {
        try { action(); return false; }
        catch (T) { return true; }
    }

    static bool Ran(string dir, string scenario) => File.Exists(Path.Combine(dir, $"{scenario}-1.json"));

    // Uses the same Cli.Parse, Cli.RunScenarios and Cli.Handle as Main. Hosted plans are built
    // with `with` because the real CLI rejects --hosted together with --default-one-item.
    static void DefaultOneItemTests(string output)
    {
        foreach (var rejected in new[] {
            new[] { "--default-one-item", "--hosted" }, new[] { "--default-one-item", "--arm-one-item" },
            new[] { "--default-one-item", "--varied-amounts" }, new[] { "--default-one-item", "--emergency-stop" },
            new[] { "--default-one-item", "--emergency-stop", "--manual-hotkey" }, new[] { "--default-one-item", "--stop-repeat=2" },
            new[] { "--default-one-item", "100" }, new[] { "--default-one-item", "1" }, new[] { "--default-one-item", "1000" } })
            Check(Throws<ArgumentException>(() => Cli.Parse(rejected)));
        var one = Cli.Parse(["--default-one-item", "--evidence-dir=x"]);
        Check(one is { DefaultOneItem: true, Count: 1, Hosted: false, ArmOneItem: false, Varied: false, Emergency: false, Output: "x" });
        // No-flag behavior is unchanged.
        Check(Cli.Parse([]) is { DefaultOneItem: false, Count: 1, Hosted: false, Varied: false });
        Check(Cli.Parse(["--varied-amounts"]) is { Count: 3, DefaultOneItem: false });
        Check(Cli.Parse(["1000", "--hosted"]) is { Count: 1000, Hosted: true, DefaultOneItem: false });
        Check(Throws<ArgumentException>(() => Cli.Parse(["7"])));

        Lab Exact(bool hosted, int count, string? dir)
        {
            var lab = new Lab(hosted, count, dir);
            lab.UseAdmissionProbe((bound, _) => (bound, null));
            return lab;
        }
        // PASS: exactly the first scenario, no late-write or ambiguous follow-ons.
        string pass = Path.Combine(output, "default-one-item-pass");
        foreach (var name in new[] { "default-one-item-pass", "default-plain", "default-one-item-not-ready", "default-one-item-fail" })
            Directory.CreateDirectory(Path.Combine(output, name));
        Cli.RunScenarios(one with { Hosted = true, Output = pass }, Exact);
        Check(Ran(pass, "after-flush") && !Ran(pass, "late-write") && !Ran(pass, "ambiguous-window"));
        Check(Summary(pass, "after-flush").GetProperty("status").GetString() == "pass");
        // Contrast, same harness without the flag: the existing follow-ons still run.
        string plain = Path.Combine(output, "default-plain");
        Cli.RunScenarios(Cli.Parse(["--hosted", $"--evidence-dir={plain}"]), Exact);
        Check(Ran(plain, "after-flush") && Ran(plain, "late-write") && Ran(plain, "ambiguous-window"));

        // INCONCLUSIVE (not ready): exit 7 and no follow-ons.
        string notReady = Path.Combine(output, "default-one-item-not-ready");
        Exception? raised = null;
        try
        {
            Cli.RunScenarios(one with { Hosted = true, Output = notReady }, (hosted, count, dir) =>
            {
                var lab = new Lab(hosted, count, dir);
                lab.UseAdmissionProbe((_, _) => (0, null));
                return lab;
            });
        }
        catch (Exception ex) { raised = ex; }
        Check(raised is ForegroundNotReady && Cli.Handle(raised) == 7);
        Check(Ran(notReady, "after-flush") && !Ran(notReady, "late-write") && !Ran(notReady, "ambiguous-window"));
        Check(Summary(notReady, "after-flush").GetProperty("status").GetString() == "inconclusive");

        // FAIL after a real first scenario: exit 1 and no follow-ons.
        string failed = Path.Combine(output, "default-one-item-fail");
        raised = null;
        try { Cli.RunScenarios(one with { Hosted = true, Output = failed }, Exact, run => () => { run(); throw new IOException("injected"); }); }
        catch (Exception ex) { raised = ex; }
        Check(raised is IOException && Cli.Handle(raised) == 1);
        Check(Ran(failed, "after-flush") && !Ran(failed, "late-write") && !Ran(failed, "ambiguous-window"));
        Check(Summary(failed, "after-flush").GetProperty("status").GetString() == "fail");
        Check(Cli.Handle(new ArmInconclusive(ArmReason.NotMatching)) == 7 && Cli.Handle(new ScopeException(5, "x")) == 5);
        // The existing evidence verifier accepts a flat directory only. Keep each control's
        // filenames distinct without changing the actual CLI scenario names under test.
        foreach (var dir in new[] { pass, plain, notReady, failed })
        {
            foreach (var file in Directory.GetFiles(dir))
                File.Move(file, Path.Combine(output, $"{Path.GetFileName(dir)}-{Path.GetFileName(file)}"));
            Directory.Delete(dir);
        }
    }

    static void AdmissionUnitTests()
    {
        foreach (var relation in Enum.GetValues<ForegroundRelation>())
            Check(AdmissionDecision.Admits(relation) == (relation == ForegroundRelation.ExpectedWindow));
        // Admission authorizes nothing later: after an exact match, the worker's first
        // non-matching sample still refuses, with no grace and no second look deciding.
        const nint expected = 1;
        const uint target = 1;
        Check(AdmissionDecision.Admits(ForegroundGuard.Classify(expected, expected, target, _ => target)));
        var samples = new Queue<nint>([2, 2]);
        var guard = new ForegroundGuard(samples.Dequeue, _ => target, () => 5);
        var context = new DiagnosticContext();
        try { guard.Check(expected, target, ResolvePoint.BeforeSet, context); throw new InvalidDataException("No refusal."); }
        catch (InvalidOperationException) { Check(context.Reason == UiaReason.ForegroundMismatch && context.Foreground?.Refused.Relation == ForegroundRelation.OtherFixtureWindow); }
    }

    static void ExpectNotReady(string output, string name, Func<nint, uint, (nint, uint?)> probe, ForegroundRelation relation)
    {
        var lab = new Lab(true, 1, output);
        lab.UseAdmissionProbe((bound, pid) => probe(bound, pid));
        bool refused = false;
        try { lab.Execute($"admission-{name}", () => lab.Run()); }
        catch (ForegroundNotReady ex) { refused = ex.Relation == relation; }
        Check(refused);
        var summary = Summary(output, $"admission-{name}");
        var admission = summary.GetProperty("admission");
        Check(summary.GetProperty("status").GetString() == "inconclusive" && summary.GetProperty("quiescent").GetBoolean());
        Check(admission.GetProperty("mode").GetString() == "injected" && admission.GetProperty("outcome").GetString() == "not_ready" &&
            admission.GetProperty("admitted").GetInt32() == 0 && admission.GetProperty("ordinal").GetInt32() == 1 &&
            admission.GetProperty("relation").GetString() == JsonNamingPolicy.SnakeCaseLower.ConvertName(relation.ToString()));
        Check(summary.GetProperty("window_events").GetProperty("set_value").GetArrayLength() == 0);
        var (rows, intentCreated) = lab.ZeroEffectEvidence();
        Check(rows == 0 && !intentCreated); // no durable intent, no target mutation
    }

    // Injected observations: they prove the admission rule and its zero-effect refusal, not native foreground.
    static void AdmissionControls(string output)
    {
        var lab = new Lab(true, 1, output);
        lab.UseAdmissionProbe((bound, _) => (bound, null)); // exact bound window; owner never consulted
        lab.Execute("admission-exact", () => lab.Run());
        var ok = Summary(output, "admission-exact");
        var admission = ok.GetProperty("admission");
        Check(ok.GetProperty("status").GetString() == "pass" && admission.GetProperty("outcome").GetString() == "admitted" &&
            admission.GetProperty("relation").GetString() == "expected_window" && admission.GetProperty("admitted").GetInt32() == 1);
        Check(Items(ok.GetProperty("window_events").GetProperty("set_value")).Count() == 3);
        // Hosted without a probe stays off: hosted is not foreground acceptance.
        Check(Summary(output, "window-control-baseline").GetProperty("admission").GetProperty("mode").GetString() == "off_hosted");

        ExpectNotReady(output, "no-foreground", (_, _) => (0, null), ForegroundRelation.NoForeground);
        ExpectNotReady(output, "other-fixture-window", (bound, pid) => (bound ^ 0x10, pid), ForegroundRelation.OtherFixtureWindow);
        ExpectNotReady(output, "other-process", (bound, pid) => (bound ^ 0x10, pid + 1), ForegroundRelation.OtherProcess);
        ExpectNotReady(output, "owner-unavailable", (bound, _) => (bound ^ 0x10, null), ForegroundRelation.OwnerUnavailable);
    }

    static void WindowLogTests()
    {
        const nint main = 0x7A5B3C4D; // sentinel: must never appear in published JSON
        long clock = 0;
        RawLookup Fixture(long hwnd, long root, RawLinkKind rootKind, long owner, RawLinkKind ownerKind) =>
            new(hwnd, ++clock, true, true, rootKind == RawLinkKind.Fixture ? root : 0, rootKind,
                ownerKind == RawLinkKind.Fixture ? owner : 0, ownerKind);

        var log = new WindowEventLog(main);
        log.Record(WindowEventKind.Show, 0x2001, 10, _ => Fixture(0x2001, 0x2001, RawLinkKind.Fixture, main, RawLinkKind.Fixture));
        log.Record(WindowEventKind.Hide, 0x2002, 11, _ => Fixture(0x2002, 0x2002, RawLinkKind.Fixture, 0, RawLinkKind.Outside));
        log.Record(WindowEventKind.Destroy, 0x2001, 12, _ => throw new InvalidDataException("destroy must not query"));
        log.Record(WindowEventKind.Destroy, 0x9999, 13, null); // never sighted: ignored
        var report = log.Report(CaptureStatus.Captured, true);
        Check(report.Events.Count == 3 && report.Aliases.Count == 3 && !report.Truncated);
        Check(report.Aliases[0] is { Alias: 0, Preexisting: true, Main: true });
        var shown = report.Events[0].Lookup!;
        Check(shown.Root.Kind == WindowLinkKind.Self && shown.Owner.Kind == WindowLinkKind.Main && shown.Owner.Alias == 0);
        Check(report.Events[1].Lookup!.Owner is { Kind: WindowLinkKind.Outside, Alias: null });
        Check(report.Events[2].Kind == WindowEventKind.Destroy && report.Events[2].Lookup == null);
        string json = JsonSerializer.Serialize(report, new JsonSerializerOptions
        {
            PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
            Converters = { new System.Text.Json.Serialization.JsonStringEnumConverter(JsonNamingPolicy.SnakeCaseLower) },
        });
        Check(!json.Contains("2052799565") && !json.Contains("7A5B3C4D", StringComparison.OrdinalIgnoreCase) &&
            !json.Contains("8193") && !json.Contains("8194"));

        // A failed lookup leaves the event, never throws into the hook.
        var failing = new WindowEventLog(main);
        failing.Record(WindowEventKind.Create, 0x3001, 1, _ => throw new InvalidDataException());
        Check(failing.Report(CaptureStatus.Captured, true).Events is [{ Lookup: null }]);

        // Fixed event cap: later events are dropped and explicitly flagged.
        var events = new WindowEventLog(main);
        for (int i = 0; i < WindowEventLog.MaxEvents + 6; i++) events.Record(WindowEventKind.Show, main, i + 1, null);
        var capped = events.Report(CaptureStatus.Captured, true);
        Check(capped.Events.Count == WindowEventLog.MaxEvents && capped.DroppedEvents == 6 && capped.Truncated);
        Check(capped.Events[^1].Sequence == WindowEventLog.MaxEvents);

        // Fixed alias cap: new handles beyond it are dropped and flagged, known ones still record.
        var aliases = new WindowEventLog(main);
        for (int i = 0; i < WindowEventLog.MaxAliases + 4; i++) aliases.Record(WindowEventKind.Create, 0x4000 + i, i + 1, null);
        aliases.Record(WindowEventKind.Show, main, 99, null);
        var bounded = aliases.Report(CaptureStatus.Captured, true);
        Check(bounded.Aliases.Count == WindowEventLog.MaxAliases && bounded.DroppedAliasEvents == 5 && bounded.Truncated);
        Check(bounded.Events.Count == WindowEventLog.MaxAliases - 1 + 1 && bounded.Events[^1].Alias == 0);

        // Closing the log stops recording: a callback after hook teardown is inert.
        aliases.Close();
        aliases.Record(WindowEventKind.Hide, main, 100, null);
        Check(aliases.Report(CaptureStatus.Captured, true).Events.Count == bounded.Events.Count);

        // A real query of a handle that cannot exist yields unknown relationships.
        var gone = WindowQuery.Query(0x00123456, 1, () => 1);
        Check(!gone.Exists && !gone.Visible && gone.RootKind == RawLinkKind.Unknown && gone.OwnerKind == RawLinkKind.Unknown &&
            gone.Root == 0 && gone.Owner == 0);

        // Startup-timeout race: Stop runs while the hook thread has not yet started. The late
        // thread must see the cancellation, install no hook and exit without a quit message.
        using (var hold = new ManualResetEventSlim(false))
        {
            var late = WindowEventCapture.Start(new WindowEventLog(0), (uint)Environment.ProcessId, () => 1,
                startupTimeoutMs: 50, threadGate: () => hold.Wait(10_000))
                ?? throw new InvalidDataException("Capture not created.");
            Check(!late.Installed); // Start returned via its timeout, after Stop, with the thread still held
            Check(!late.WaitForExit(0));
            hold.Set();
            Check(late.WaitForExit(5000));
            var cancelled = late.Report();
            Check(!late.Installed && cancelled.Status == CaptureStatus.Unavailable && cancelled.HooksReleased);
            late.Stop();
        }

        // Real hooks install, scope to a PID and are released on teardown, repeatedly.
        for (int i = 0; i < 3; i++)
        {
            var hooked = WindowEventCapture.Start(new WindowEventLog(0), (uint)Environment.ProcessId, () => 1)
                ?? throw new InvalidDataException("Capture not created.");
            Check(hooked.Installed);
            hooked.Stop();
            hooked.Stop();
            var closed = hooked.Report();
            Check(closed.Status == CaptureStatus.Captured && closed.HooksReleased);
        }
    }

    static void ContractTests()
    {
        var context = new DiagnosticContext { Ordinal = 16, Phase = WorkerPhase.UiaResolve };
        // Provider errors remain distinct from our guard refusals; capture does not
        // stringify provider-controlled exception text or inner exceptions.
        foreach (var reason in new[] { UiaReason.ValuePatternResolution, UiaReason.InvokePatternResolution,
            UiaReason.RootProperties, UiaReason.ControlProperties })
        {
            context.At(reason, UiaControl.EmployeeId);
            var error = new COMException("PRIVATE_SENTINEL title/path/value", unchecked((int)0x80040201));
            var failure = context.Capture(error);
            Check(failure.Reason == reason && failure.Type == SafeException.COMException && failure.Hresult == "0x80040201");
            Check(!JsonSerializer.Serialize(failure).Contains("PRIVATE_SENTINEL"));
            string token = Guid.NewGuid().ToString("N");
            using var supervisor = new WorkerDiagnostic(token, create: true);
            using var worker = new WorkerDiagnostic(token);
            using var isolatedProbe = new WorkerDiagnostic(Guid.NewGuid().ToString("N"), create: true);
            Check(supervisor.Read() == null);
            worker.Write(failure);
            Check(supervisor.Read() == failure && isolatedProbe.Read() == null);
            using var raw = MemoryMappedFile.OpenExisting($"Local\\Lensweft-{token}-diagnostic");
            using var view = raw.CreateViewAccessor();
            view.Write(12, int.MaxValue); // unknown reason is never serialized as arbitrary data
            Check(supervisor.Read() == null);
            worker.Write(failure);
            view.Write(0, 0); // incomplete publication (worker terminated during write)
            Check(supervisor.Read() == null);
        }
        context.Ordinal = int.MaxValue;
        Check(context.Capture(new Exception("PRIVATE_SENTINEL")).Ordinal == 1000);
        Check(context.Capture(new Exception()).Type == SafeException.Other);
        int calls = 0;
        try
        {
            UiaObservation.Read<int>(() => { calls++; throw new InvalidOperationException(); });
            throw new InvalidDataException("Guard unexpectedly succeeded.");
        }
        catch (InvalidOperationException) { Check(calls == 1); }
        calls = 0;
        try
        {
            UiaObservation.Read<int>(() => { calls++; throw new COMException("PRIVATE_SENTINEL", unchecked((int)0x80010100)); });
            throw new InvalidDataException("Provider unexpectedly succeeded.");
        }
        catch (COMException) { Check(calls == 3); }
    }
    static void ForegroundTests()
    {
        const nint expected = 1;
        const uint target = 1;
        const long initial = 10;
        foreach (var (hwnd, relation) in new (nint, ForegroundRelation)[] {
            (0, ForegroundRelation.NoForeground), (2, ForegroundRelation.OtherFixtureWindow),
            (3, ForegroundRelation.OtherProcess), (4, ForegroundRelation.OwnerUnavailable),
        })
        {
            var samples = new Queue<nint>([expected, hwnd, expected]);
            long clock = initial;
            var guard = new ForegroundGuard(samples.Dequeue,
                handle => handle == 4 ? null : (uint)handle - 1, () => clock++);
            var context = new DiagnosticContext { Ordinal = 16, Phase = WorkerPhase.UiaResolve };
            context.At(UiaReason.ForegroundRead, UiaControl.Root);
            guard.Check(expected, target, ResolvePoint.BeforeSet, context);
            Check(context.Foreground == null && samples.Count == 2);

            WorkerFailure? failure = null;
            try { guard.Check(expected, target, ResolvePoint.BeforeReadback, context); }
            catch (InvalidOperationException ex) { failure = context.Capture(ex); }
            Check(failure is { Ordinal: 16, Phase: WorkerPhase.UiaResolve, Reason: UiaReason.ForegroundMismatch,
                Control: UiaControl.Root, Type: SafeException.InvalidOperationException, Hresult: "0x80131509" });
            Check(failure?.Foreground == new ForegroundFailure(ResolvePoint.BeforeReadback, initial,
                new(initial + 1, relation), new(initial + 2, ForegroundRelation.ExpectedWindow)));
            Check(samples.Count == 0);
            string token = Guid.NewGuid().ToString("N");
            using var supervisor = new WorkerDiagnostic(token, create: true);
            using var worker = new WorkerDiagnostic(token);
            worker.Write(failure!);
            Check(supervisor.Read() == failure);
        }

        var persistent = new ForegroundGuard(() => 0, _ => throw new InvalidDataException(), () => initial);
        var startup = new DiagnosticContext();
        try { persistent.Check(expected, target, ResolvePoint.BeforeSet, startup); }
        catch (InvalidOperationException) { }
        Check(startup.Foreground == new ForegroundFailure(ResolvePoint.BeforeSet, null,
            new(initial, ForegroundRelation.NoForeground), new(initial, ForegroundRelation.NoForeground)));

        string nonce = Guid.NewGuid().ToString("N");
        using var timings = new ChildTimings(nonce, create: true);
        using var fixture = new ChildTimings(nonce);
        fixture.RecordFixtureEvent(FixtureEvent.ShownReady);
        fixture.RecordFixtureEvent(FixtureEvent.Activated);
        for (int i = 0; i < 34; i++) fixture.RecordFixtureEvent(FixtureEvent.Deactivated);
        var lifecycle = timings.ReadFixtureLifecycle();
        Check(lifecycle.Truncated && lifecycle.Events.Count == 32);
        Check(lifecycle.Events[0].Event == FixtureEvent.ShownReady && lifecycle.Events[1].Event == FixtureEvent.Activated &&
            lifecycle.Events[1].ElapsedUs >= lifecycle.Events[0].ElapsedUs && timings.ElapsedUs() >= lifecycle.Events[^1].ElapsedUs);
    }

}

sealed partial class Lab
{
    public JsonDocument ReadPreAckSummary(string scenario) =>
        JsonDocument.Parse(File.ReadAllText(Path.Combine(run, $"{scenario}-{count}.json")));

    public int? PreAckExitCode { get; private set; }

    public void FailDiagnosticWorker()
    {
        // The last key is gated. A missed refusal cannot silently become a successful save.
        LaunchFixture(count.ToString("D6"), diagnosticFault: count == 1 ? "root-name" : "window-recreate");
        nint bound = fixture!.MainWindowHandle;
        LaunchOwnedWorker(fixture.Id, fixture.StartTime.ToUniversalTime().Ticks, bound);
        while (item < count)
        {
            item++;
            action.Restart();
            if (item == count && count > 1) RecreateDiagnosticWindow(bound);
            stage = "journal_intent";
            string key = item.ToString("D6");
            var request = new SaveRequest(key, "1250.50", Journal(0, "uia-intent", run, store, key, "1250.50"));
            stage = "worker_send";
            Send(worker, request);
            stage = "wait_ack";
            try { Wait("ack"); }
            catch (IOException)
            {
                // Sample before Execute stops either process. Never replace the first fault.
                try
                {
                    if (worker.HasExited && !fixture.HasExited) PreAckExitCode = worker.ExitCode;
                }
                catch { /* Exit evidence remains unavailable. */ }
                throw;
            }
            acknowledged++;
        }
        throw new InvalidDataException("Expected worker failure was not observed.");
    }

    public void RejectDiagnosticFault(string fault, UiaReason expected)
    {
        LaunchFixture("000001", diagnosticFault: fault);
        item = 1;
        stage = "journal_intent";
        var request = new SaveRequest("000001", "1250.50", Journal(0, "uia-intent", run, store, "000001", "1250.50"));
        LaunchOwnedWorker(fixture!.Id, fixture.StartTime.ToUniversalTime().Ticks, fixture.MainWindowHandle);
        stage = "diagnostic_guard_refusal";
        try
        {
            Send(worker, request);
            JoinInBudget(worker);
            var failure = workerDiagnostics.Single().Diagnostic.Read();
            if (worker.ExitCode != 1 || failure?.Reason != expected || failure.Ordinal != 1 ||
                failure.Phase != WorkerPhase.UiaResolve || failure.Type != SafeException.InvalidOperationException ||
                failure.Hresult != "0x80131509") throw new InvalidDataException("Wrong guard diagnostic.");
        }
        finally { Stop(worker); }
        Stop(fixture);
        stage = "recovery";
        using var report = JsonDocument.Parse(Journal(2, "uia-recover", run, store));
        if (report.RootElement.GetProperty("rows").GetInt32() != 0 ||
            report.RootElement.GetProperty("attention")[0].GetProperty("reason").GetString() != "absent")
            throw new InvalidDataException("Guard refusal mutated the target.");
    }
}

sealed partial class Lab
{
    void RecreateDiagnosticWindow(nint bound)
    {
        stage = "window_control";
        signals["control"].Set();
        Wait("control-done", requireWorker: worker != null);
        using var after = Process.GetProcessById(fixture!.Id);
        // The worker keeps the original binding. A recycled handle value would make
        // this control inconclusive, so fail rather than risk a real Save.
        if (after.MainWindowHandle == bound) throw new InvalidDataException("Recreated handle value was reused.");
    }

    // Window-event control: one injected fixture behavior, one synthetic item, one
    // refusal. Asserts the existing safety outcome: zero rows, retained absent intent.
    public void RejectWindowControl(string control)
    {
        LaunchFixture("000001", diagnosticFault: control);
        item = 1;
        stage = "journal_intent";
        var request = new SaveRequest("000001", "1250.50", Journal(0, "uia-intent", run, store, "000001", "1250.50"));
        long ticks = fixture!.StartTime.ToUniversalTime().Ticks;
        nint bound = fixture.MainWindowHandle;
        int expected = 4;
        if (control == "window-recreate")
        {
            RecreateDiagnosticWindow(bound);
            expected = 5;
        }
        stage = "window_control_refusal";
        LaunchOwnedWorker(fixture.Id, ticks, bound);
        ExpectRefusal(worker, request, expected);
        Stop(fixture);
        stage = "recovery";
        using var report = JsonDocument.Parse(Journal(2, "uia-recover", run, store));
        if (report.RootElement.GetProperty("rows").GetInt32() != 0 ||
            report.RootElement.GetProperty("attention")[0].GetProperty("reason").GetString() != "absent")
            throw new InvalidDataException("Window control mutated the target.");
    }
}
