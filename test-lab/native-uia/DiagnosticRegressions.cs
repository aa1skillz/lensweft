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
        // Verify the exact failure route reported by independent QA: supervisor
        // observes worker exit as IOException, yet retains the worker guard detail.
        var failed = new Lab(true, 1, output);
        bool observed = false;
        try { failed.Execute("diagnostic-expected-supervisor-failure", failed.FailDiagnosticWorker); }
        catch (IOException) { observed = true; }
        Check(observed);
        using var summary = JsonDocument.Parse(File.ReadAllText(Path.Combine(output, "diagnostic-expected-supervisor-failure-1.json")));
        var root = summary.RootElement;
        Check(root.GetProperty("status").GetString() == "fail");
        Check(root.GetProperty("failure").GetProperty("type").GetString() == "IOException");
        Check(root.GetProperty("failure").GetProperty("hresult").GetString() == "0x80131620");
        var detail = root.GetProperty("worker_diagnostics")[0].GetProperty("failure");
        Check(detail.GetProperty("reason").GetString() == "root_name_mismatch");
        Check(detail.GetProperty("ordinal").GetInt32() == 1 && detail.GetProperty("phase").GetString() == "uia_resolve");
        Check(detail.GetProperty("type").GetString() == "invalid_operation_exception" &&
            detail.GetProperty("hresult").GetString() == "0x80131509");
        Check(root.GetProperty("quiescent").GetBoolean());
        Check(root.GetProperty("partial_reconciliation").GetProperty("rows").GetInt32() == 0);
        var lifecycle = root.GetProperty("activation").GetProperty("fixture").GetProperty("events");
        Check(lifecycle.EnumerateArray().Any(e => e.GetProperty("event").GetString() == "shown_ready" &&
            e.GetProperty("elapsed_us").GetInt64() > 0));
        ContractTests();
        ForegroundTests();
        Console.WriteLine("PASS foreground diagnostics: first-sample refusal, transient recheck, owner classes, bounded fixture lifecycle");
        Console.WriteLine("PASS diagnostic regressions: 8 native guard refusals, protocol isolation, sanitization and bounded observation retries");
    }

    static void Check(bool condition)
    {
        if (!condition) throw new InvalidDataException("Diagnostic regression failed.");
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
    public void FailDiagnosticWorker()
    {
        LaunchFixture("000001", diagnosticFault: "root-name");
        item = 1;
        stage = "journal_intent";
        var request = new SaveRequest("000001", "1250.50", Journal(0, "uia-intent", run, store, "000001", "1250.50"));
        worker = LaunchWorker(fixture!.Id, fixture.StartTime.ToUniversalTime().Ticks, fixture.MainWindowHandle);
        Send(worker, request);
        stage = "wait_ack";
        Wait("ack");
        throw new InvalidDataException("Expected worker failure was not observed.");
    }

    public void RejectDiagnosticFault(string fault, UiaReason expected)
    {
        LaunchFixture("000001", diagnosticFault: fault);
        item = 1;
        stage = "journal_intent";
        var request = new SaveRequest("000001", "1250.50", Journal(0, "uia-intent", run, store, "000001", "1250.50"));
        worker = LaunchWorker(fixture!.Id, fixture.StartTime.ToUniversalTime().Ticks, fixture.MainWindowHandle);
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
