using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.ExceptionServices;
using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.Win32;

static class Program
{
    [MTAThread]
    static int Main(string[] args)
    {
        try
        {
            if (args is ["--stop-worker", var stopPid, var stopTicks, var stopWindow, var stopMode, var stopNonce, var incarnation, var diagnosticToken]
                && stopMode is "lab" or "hosted")
            {
                using var fence = new WorkerFence(stopNonce, incarnation);
                Adapter.Run(int.Parse(stopPid), long.Parse(stopTicks), (nint)long.Parse(stopWindow), stopMode == "lab", stopNonce, diagnosticToken, fence);
                return 0;
            }
            if (args is ["--fault-coordinator", var runNonce, var pid, var ticks, var hwnd,
                var mode, var token, var directory] && mode == "hosted")
            {
                Lab.FaultCoordinator(runNonce, pid, ticks, hwnd, mode, token, directory);
                return 0;
            }
            if (args is ["--diagnostic-regressions", var evidence])
            {
                DiagnosticRegressions.Run(evidence);
                return 0;
            }
            var plan = Cli.Parse(args);
            bool hosted = plan.Hosted, varied = plan.Varied, emergency = plan.Emergency, manualHotkey = plan.ManualHotkey,
                armOneItem = plan.ArmOneItem;
            string? output = plan.Output;
            int repeats = plan.Repeats, count = plan.Count;
            var inputs = plan.Inputs;
            string product = (string?)Registry.GetValue(
                @"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\ProductOptions", "ProductType", "") ?? "";
            using var self = Process.GetCurrentProcess();
            Console.WriteLine($"environment={(hosted ? "hosted" : "windows11-lab")} OS={Environment.OSVersion.Version} count={count}");
            if (!hosted && (!OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22000) ||
                product != "WinNT" || self.SessionId == 0 || !Environment.UserInteractive))
                throw new InvalidOperationException("Windows 11 interactive client session required.");
            if (emergency)
            {
                if (varied || inputs.Length != 0) throw new ArgumentException("Stop cases use one synthetic item each.");
                StopSuite.Run(hosted, output, repeats, manualHotkey);
                return 0;
            }
            if (armOneItem)
            {
                // Opt-in, interactive only: exactly one selected one-item scenario. No varied, 100/1000,
                // late-write or ambiguous follow-ons, and no injected click on this path.
                if (hosted || varied || count != 1 || inputs.Length != 0)
                    throw new ArgumentException("--arm-one-item is interactive and exactly one item.");
                var armed = new Lab(false, 1, output);
                armed.UseArm(new ArmOptions(ArmMode.Operator));
                armed.Execute("armed-one-item", () => armed.Run());
                Console.WriteLine("PASS interactive Windows 11 armed one item");
                return 0;
            }
            Cli.RunScenarios(plan);
            if (plan.DefaultOneItem) { Console.WriteLine("PASS interactive Windows 11 default one item"); return 0; }
            Console.WriteLine($"PASS {(hosted ? "hosted Windows" : "interactive Windows 11")} native UIA recovery count={count}");
            return 0;
        }
        catch (Exception ex) { return Cli.Handle(ex); }
    }
}

sealed partial class Lab
{
    readonly bool hosted;
    readonly int count;
    readonly string bundle = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, ".."));
    readonly string nonce = Guid.NewGuid().ToString("N");
    readonly string run;
    readonly string store;
    readonly string? output;
    readonly string commit;
    readonly ChildTimings childTimings;
    readonly RunMeasurements measurements;
    readonly Dictionary<string, EventWaitHandle> signals = new();
    readonly Stopwatch runClock = Stopwatch.StartNew();
    readonly Stopwatch action = new();
    // Whole-run budget. It bounds CI duration only; the 30-second per-item action budget is the
    // per-item limit and is the same everywhere. Interactive Windows 11 keeps 20 minutes. Hosted
    // Windows Server runners differ about 4x in per-item cost (process start), so a slow runner
    // needs about 26 minutes for 1000 items; hosted runs get 35 (see README, "Run budget").
    readonly TimeSpan runBudget;
    EmergencyStop? dispatcher;
    Process? fixture;
    Process? worker;
    readonly List<(Process Process, WorkerDiagnostic Diagnostic, nint BoundWindow)> workerDiagnostics = new();
    ForegroundSample? afterReady;
    ForegroundSample? onSupervisorFailure;
    (int Ordinal, bool? ReadyWindowMatchesBinding, ForegroundSample? Sample)? dispatchForeground;
    nint readyWindow;
    // Report-only startup observation (who owns the foreground). Never used for admission.
    IReadOnlySet<uint> launcherChain = new HashSet<uint>();
    OwnerSample? ownerAtLaunch, ownerAfterReady, ownerBeforeDispatch, ownerOnFailure;
    LauncherContext? launcherContext;
    WindowEventLog? windowLog;
    WindowEventCapture? windowCapture;
    string stage = "setup";
    int item;
    int acknowledged;
    bool childJoinFailed;

    public Lab(bool hosted, int count, string? output)
    {
        this.hosted = hosted;
        this.count = count;
        runBudget = TimeSpan.FromMinutes(hosted ? 35 : 20);
        this.output = output;
        measurements = new(count);
        commit = File.ReadAllText(Path.Combine(bundle, "BUILD_COMMIT")).Trim().ToLowerInvariant();
        if (commit.Length != 40 || !commit.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid build commit.");
        run = Directory.CreateTempSubdirectory("Lensweft-Uia-").FullName;
        store = Path.Combine(run, "store");
        Console.WriteLine($"commit={commit}");
        if (!hosted) Console.WriteLine($"evidence={run}");
        childTimings = new(nonce, create: true);
        foreach (var name in new[] { "ready", "entered", "permit-write", "flushed", "release", "ack", "worker-blocked", "worker-hold", "control", "control-done", "arm-enable", "arm-inject", "arm-ack", "armed" })
            signals.Add(name, new EventWaitHandle(false, EventResetMode.AutoReset, $"Local\\Lensweft-{nonce}-{name}"));
    }

    (int Milliseconds, string Kind) Budget()
    {
        double actionMs = 30_000 - action.Elapsed.TotalMilliseconds;
        double runMs = runBudget.TotalMilliseconds - runClock.Elapsed.TotalMilliseconds;
        string kind = runMs <= actionMs ? "total" : "action";
        int ms = (int)Math.Min(actionMs, runMs);
        if (ms <= 0) throw new DeadlineExpired(kind);
        return (ms, kind);
    }

    static Process Start(string exe, string[] args, bool input = false, bool journal = false, bool trace = false)
    {
        var info = new ProcessStartInfo(exe) { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = input, RedirectStandardOutput = journal, RedirectStandardError = journal };
        if (trace) info.Environment["LENSWEFT_UIA_TIMING"] = "1";
        foreach (var arg in args) info.ArgumentList.Add(arg);
        return Process.Start(info) ?? throw new IOException($"Could not start {Path.GetFileName(exe)}.");
    }

    void Stop(Process? process)
    {
        try
        {
            if (process == null || process.HasExited) return;
            try { process.Kill(entireProcessTree: true); }
            catch (Exception ex) when (ex is (InvalidOperationException or Win32Exception) && process.HasExited) { }
            if (!process.WaitForExit(5000)) throw new TimeoutException("Owned process did not exit.");
        }
        catch
        {
            childJoinFailed = true;
            throw;
        }
    }

    void JoinInBudget(Process process)
    {
        var budget = Budget();
        if (!process.WaitForExit(budget.Milliseconds)) throw new DeadlineExpired(budget.Kind);
    }

    string Journal(int expected, params string[] args)
    {
        measurements.JournalTrace("");
        _ = Budget();
        long stamp = Stopwatch.GetTimestamp();
        // Every lab intent carries a durable one-use grant; the worker spends it
        // immediately before its first SetValue (see DurableGrant).
        if (args[0] == "uia-intent") args = [.. args, "--durable-grant"];
        using var process = Start(Path.Combine(bundle, "lensweft-journal.exe"), args, journal: true, trace: true);
        if (args[0] == "uia-intent")
            measurements.Record("journal_spawn", Stopwatch.GetElapsedTime(stamp).TotalMilliseconds);
        Task<string>? stderr = null;
        try
        {
            var output = process.StandardOutput.ReadToEndAsync();
            stderr = process.StandardError.ReadToEndAsync();
            JoinInBudget(process);
            if (process.ExitCode != expected) throw new IOException("Journal exited unexpectedly.");
            measurements.Record(args[0] == "uia-intent" ? "journal_intent" : stage,
                Stopwatch.GetElapsedTime(stamp).TotalMilliseconds);
            return output.GetAwaiter().GetResult().Trim();
        }
        finally
        {
            Stop(process);
            if (stderr != null) measurements.JournalTrace(stderr.GetAwaiter().GetResult());
        }
    }

    void Wait(string name, bool requireWorker = true)
    {
        while (!signals[name].WaitOne(Math.Min(100, Budget().Milliseconds)))
        {
            if (fixture!.HasExited || (requireWorker && (worker?.HasExited ?? false)))
                throw new IOException($"Owned process exited before {name}.");
        }
    }

    void LaunchFixture(string lastKey, bool ambiguous = false, string? diagnosticFault = null)
    {
        stage = "fixture_ready";
        action.Restart();
        var args = new List<string> { "--store", store, "--uia-lab", nonce, lastKey };
        if (ambiguous) args.Add("--ambiguous-window");
        if (diagnosticFault != null) args.AddRange(["--diagnostic-fault", diagnosticFault]);
        if (armOptions != null)
        {
            args.Add("--arm-one-item");
            if (armOptions.Fault != null) args.AddRange(["--arm-fault", armOptions.Fault]);
        }
        try { launcherChain = StartupOwner.NativeAncestors(); }
        catch { Console.Error.WriteLine("startup_owner=unavailable"); }
        ownerAtLaunch = ObserveOwner();
        fixture = Start(Path.Combine(bundle, "fixture/LensweftQa.exe"), args.ToArray());
        Wait("ready");
        ownerAfterReady = ObserveOwner();
        try
        {
            launcherContext = new(StartupOwner.ConsoleWindow() != 0, launcherChain.Count,
                StartupOwner.SameSession((uint)fixture.Id));
        }
        catch { Console.Error.WriteLine("startup_owner=unavailable"); }
        if (!hosted)
        {
            try
            {
                // Use a separate Process instance so a diagnostic lookup cannot
                // populate the worker binding's MainWindowHandle cache.
                using var observedFixture = Process.GetProcessById(fixture.Id);
                readyWindow = observedFixture.MainWindowHandle;
                afterReady = ObserveForeground(readyWindow);
            }
            catch { Console.Error.WriteLine("foreground_ready_sample=unavailable"); }
        }
        StartWindowCapture();
    }

    // Starts after the fixture is ready and before any dispatch, so startup child
    // windows do not consume the event cap. A failure never changes the run outcome.
    void StartWindowCapture()
    {
        if (armOptions?.SuppressCapture == true) return; // hosted control for an unavailable hook
        try
        {
            windowCapture?.Stop();
            using var observed = Process.GetProcessById(fixture!.Id);
            windowLog = new WindowEventLog(observed.MainWindowHandle, childTimings.Controls.Enabled);
            windowCapture = WindowEventCapture.Start(windowLog, (uint)fixture.Id, childTimings.ElapsedUs);
        }
        catch { Console.Error.WriteLine("window_capture=unavailable"); }
    }

    // Idempotent; stops the hooks at worker completion, before fixture teardown floods the cap.
    void StopWindowCapture()
    {
        try { windowCapture?.Stop(); }
        catch { Console.Error.WriteLine("window_capture_stop=unavailable"); }
    }

    OwnerSample? ObserveOwner()
    {
        try
        {
            return StartupOwner.Observe(launcherChain, fixture is { } f ? (uint)f.Id : null,
                worker is { } w ? (uint)w.Id : null, childTimings.ElapsedUs);
        }
        catch { Console.Error.WriteLine("startup_owner=unavailable"); return null; }
    }

    ForegroundSample? ObserveForeground(nint expected)
    {
        try { return ForegroundGuard.Observe(expected, (uint)fixture!.Id, childTimings.ElapsedUs); }
        catch { Console.Error.WriteLine("foreground_sample=unavailable"); return null; }
    }

    [System.Diagnostics.CodeAnalysis.MemberNotNull(nameof(worker))]
    void LaunchOwnedWorker(int pid, long ticks, nint window)
    {
        worker = LaunchWorker(pid, ticks, window);
        dispatcher!.Own(worker);
    }

    Process LaunchWorker(int pid, long ticks, nint window)
    {
        dispatcher ??= new EmergencyStop(nonce);
        return StartWorker(["--stop-worker", pid.ToString(), ticks.ToString(CultureInfo.InvariantCulture),
            window.ToInt64().ToString(CultureInfo.InvariantCulture), hosted ? "hosted" : "lab",
            nonce, dispatcher.Incarnation], window);
    }

    Process StartWorker(string[] args, nint boundWindow)
    {
        // Existing scenarios use at most five workers. Bound even accidental growth.
        if (workerDiagnostics.Count >= 8) throw new InvalidOperationException("Worker diagnostic limit.");
        string token = Guid.NewGuid().ToString("N");
        var diagnostic = new WorkerDiagnostic(token, create: true);
        try
        {
            var process = Start(Environment.ProcessPath!, [.. args, token], input: true);
            workerDiagnostics.Add((process, diagnostic, boundWindow));
            return process;
        }
        catch { diagnostic.Dispose(); throw; }
    }

    void Send(Process child, SaveRequest request)
    {
        if (dispatcher != null && child == worker)
            request = request with { Grant = dispatcher.Issue(request), Journal = run };
        if (child == worker && item == 1) ownerBeforeDispatch ??= ObserveOwner();
        if (!hosted && child == worker)
        {
            nint window = workerDiagnostics.Single(entry => entry.Process == child).BoundWindow;
            dispatchForeground = (item, readyWindow == 0 ? null : readyWindow == window, ObserveForeground(window));
        }
        var budget = Budget();
        try
        {
            child.StandardInput.WriteLineAsync(JsonSerializer.Serialize(request))
                .WaitAsync(TimeSpan.FromMilliseconds(budget.Milliseconds)).GetAwaiter().GetResult();
        }
        catch (TimeoutException) { throw new DeadlineExpired(budget.Kind); }
    }

    void ExpectRefusal(Process denied, SaveRequest request, int expected)
    {
        // Execute owns the primary worker until the stop service has joined.
        using (denied == worker ? null : denied)
        {
            try
            {
                // A worker with an invalid process identity may already have
                // rejected its binding before it opens the input pipe.
                try { Send(denied, request); }
                catch (IOException) when (expected == 3) { }
                JoinInBudget(denied);
                if (denied.ExitCode != expected)
                    throw new IOException($"Worker failed to reject binding with code {expected}.");
                var failure = workerDiagnostics.Single(entry => entry.Process == denied).Diagnostic.Read();
                bool matches = expected switch
                {
                    3 => failure?.Reason is UiaReason.ProcessStartMismatch or UiaReason.ProcessSessionMismatch or UiaReason.ProcessImageMismatch,
                    4 => failure?.Reason == UiaReason.WindowAmbiguous,
                    5 => failure?.Reason == UiaReason.WindowHandleMismatch,
                    6 => failure?.Reason == UiaReason.FenceAccept,
                    _ => false,
                };
                if (!matches || failure?.Type != SafeException.ScopeException)
                    throw new InvalidDataException("Missing or incorrect refusal diagnostic.");
            }
            finally { Stop(denied); }
        }
    }

    public void RejectAmbiguous()
    {
        const string key = "000001";
        LaunchFixture(key, ambiguous: true);
        item = 1;
        stage = "journal_intent";
        var request = new SaveRequest(key, "1250.50", Journal(0, "uia-intent", run, store, key, "1250.50"));
        long ticks = fixture!.StartTime.ToUniversalTime().Ticks;
        nint hwnd = fixture.MainWindowHandle;
        stage = "ambiguous_window_refusal";
        ExpectRefusal(LaunchWorker(fixture.Id, ticks, hwnd), request, 4);
        Stop(fixture);
        stage = "recovery";
        string report = Journal(2, "uia-recover", run, store);
        using var json = JsonDocument.Parse(report);
        if (json.RootElement.GetProperty("rows").GetInt32() != 0 ||
            json.RootElement.GetProperty("attention")[0].GetProperty("reason").GetString() != "absent")
            throw new InvalidDataException("Ambiguous scope changed the target.");
        Console.WriteLine("ambiguous_window_refused=true rows=0 attention=absent");
    }

    public void Run(bool lateWrite = false, bool variedAmounts = false)
    {
        // The varied case projects the first three rows of the Steward QA HR fixture.
        string[][] employees = variedAmounts
            ? [["000001", "1001.37"], ["000002", "1002.74"], ["000003", "1004.11"]]
            : File.ReadLines(Path.Combine(bundle, "employee-amount.tsv")).Skip(1)
                .Take(count).Select(row => row.Split('\t')).ToArray();
        if (employees.Length != count || employees.Any(r => r.Length != 2) ||
            employees.Select(r => r[0]).Distinct().Count() != count)
            throw new InvalidDataException("Invalid synthetic employee manifest.");

#if READBACK_TRACE
        // Separate diagnostic build only. No new run mode or dispatch authority.
        if (!hosted && count == 100 && !lateWrite && !variedAmounts) childTimings.Controls.Enable();
#endif
        LaunchFixture(employees[^1][0]);
        stage = "worker_launch";
        long ticks = fixture!.StartTime.ToUniversalTime().Ticks;
        nint hwnd = fixture.MainWindowHandle;
        LaunchOwnedWorker(fixture.Id, ticks, hwnd);
        if (armOptions != null) ArmGate(hwnd);
        using var self = Process.GetCurrentProcess();
        measurements.ProgressAt(0, runClock.Elapsed.TotalMilliseconds, self, worker, fixture);

        foreach (var row in employees)
        {
            item++;
            // QUALIFICATION ONLY: simulate a uniformly slower hosted runner. The delay runs before the
            // per-item action clock starts, so it consumes only the whole-run budget.
            if (int.TryParse(Environment.GetEnvironmentVariable("QUAL_SLOW_ITEM_MS"), out int qualSlowMs) && qualSlowMs > 0)
                System.Threading.Thread.Sleep(qualSlowMs);
            action.Restart();
            long started = Stopwatch.GetTimestamp();
            Admit(hwnd);
            stage = "journal_intent";
            string receipt = Journal(0, "uia-intent", run, store, row[0], row[1]);
            if (receipt.Length != 32 || !receipt.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid intent receipt.");
            var request = new SaveRequest(row[0], row[1], receipt);
            if (lateWrite)
            {
                stage = "foreign_process_refusal";
                ExpectRefusal(LaunchWorker(Environment.ProcessId, ticks, hwnd), request, 3);
                stage = "wrong_window_refusal";
                ExpectRefusal(LaunchWorker(fixture.Id, ticks, 0), request, 5);
            }
            stage = "worker_send";
            Send(worker, request);
            if (item == count)
            {
                // The authoritative verifier must remain inconclusive while this
                // handler holds the target lock and can still commit.
                stage = "wait_entered";
                Wait("entered");
                if (lateWrite) Stop(worker);
                stage = "recovery_live";
                string live = Journal(2, "uia-recover", run, store);
                using var liveReport = JsonDocument.Parse(live);
                var attention = liveReport.RootElement.GetProperty("attention");
                if (attention.GetArrayLength() != count ||
                    attention.EnumerateArray().Any(a => a.GetProperty("reason").GetString() != "target_unavailable"))
                    throw new InvalidDataException("A live target supplied conclusive evidence.");
                signals["permit-write"].Set();
                stage = "wait_flushed";
                Wait("flushed", requireWorker: !lateWrite);
                stage = "pre_ack_fault";
                if (signals["ack"].WaitOne(0) || worker.HasExited != lateWrite) throw new IOException("Invalid pre-ack fault boundary.");
                Stop(worker);
                if (fixture.HasExited) throw new IOException("Target died with worker.");
                Console.WriteLine($"worker_exited=true target_alive=true fault={(lateWrite ? "before_late_write" : "after_flush")} before_ack=true ordinal={item}");
                signals["release"].Set();
            }
            stage = "wait_ack";
            Wait("ack", requireWorker: item != count);
            acknowledged++;
            measurements.Record("item_to_ack", Stopwatch.GetElapsedTime(started).TotalMilliseconds);
            if (acknowledged % 100 == 0 || acknowledged == count)
                measurements.ProgressAt(acknowledged, runClock.Elapsed.TotalMilliseconds, self, worker, fixture);
        }

        stage = "fixture_close";
        if (!fixture.CloseMainWindow()) throw new IOException("Target refused to close.");
        JoinInBudget(fixture);
        if (fixture.ExitCode != 0) throw new IOException("Target did not close cleanly.");
        stage = "recovery";
        for (int pass = 1; pass <= 2; pass++)
        {
            string report = Journal(0, "uia-recover", run, store);
            File.WriteAllText(Path.Combine(run, $"recovery-{pass}.json"), report);
            Console.WriteLine(report);
            using var json = JsonDocument.Parse(report);
            var result = json.RootElement;
            if (new[] { "rows", "verified", "intents" }.Any(p => result.GetProperty(p).GetInt32() != count) ||
                result.GetProperty("duplicates").GetInt32() != 0 || result.GetProperty("unexpected_rows").GetInt32() != 0 ||
                result.GetProperty("attention").GetArrayLength() != 0)
                throw new InvalidDataException("Unexpected reconciliation totals.");
        }
    }

    JsonElement? Inspect()
    {
        try
        {
            // Diagnostic only, after quiescence and outside the expired work budget.
            using var process = Start(Path.Combine(bundle, "lensweft-journal.exe"),
                ["uia-evidence", run, store], journal: true);
            try
            {
                var json = process.StandardOutput.ReadToEndAsync();
                _ = process.StandardError.ReadToEndAsync();
                if (!process.WaitForExit(5000) || process.ExitCode != 0) return null;
                using var document = JsonDocument.Parse(json.GetAwaiter().GetResult());
                return document.RootElement.Clone();
            }
            finally { Stop(process); }
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"partial_inspection_failed={ex.GetType().Name}");
            return null;
        }
    }

    // Raw handles never leave this method: they become per-run aliases and closed enums.
    object? ProjectWindows(ForegroundWindows? windows)
    {
        if (windows == null || windowLog == null) return null;
        try
        {
            return new
            {
                Expected = windowLog.Snapshot(windows.Expected),
                Refused = windows.Refused is { } refused ? windowLog.Snapshot(refused) : null,
                Recheck = windows.Recheck is { } recheck ? windowLog.Snapshot(recheck) : null,
                windows.RefusedEqualsRecheck,
            };
        }
        catch { return null; }
    }

    static WorkerFailure? ReadDiagnostic(WorkerDiagnostic diagnostic)
    {
        try { return diagnostic.Read(); }
        catch { Console.Error.WriteLine("worker_diagnostic=unavailable"); return null; }
    }

    public void Execute(string scenario, Action test)
    {
        Exception? failure = null;
        try { test(); }
        catch (Exception ex)
        {
            failure = ex;
            ownerOnFailure = ObserveOwner();
            if (!hosted && worker != null)
            {
                nint window = workerDiagnostics.Single(entry => entry.Process == worker).BoundWindow;
                onSupervisorFailure = ObserveForeground(window);
            }
        }
        double elapsedMs = runClock.Elapsed.TotalMilliseconds;
        static int? ObservedExit(Process? process)
        {
            try { return process is { HasExited: true } ? process.ExitCode : null; }
            catch (InvalidOperationException) { return null; }
            catch (Win32Exception) { return null; }
        }
        bool observe = childTimings.Controls.Enabled;
        var preCleanup = observe ? new { Worker = ObservedExit(worker), Fixture = ObservedExit(fixture) } : null;
        ControlReport? controls = null;
        bool quiescent;
        object timing;
        FixtureLifecycle? lifecycle = null;
        IReadOnlyList<SetValueMark>? setValueMarks = null;
        ArmRecord? armRecord = null;
        var diagnostics = new List<object>();
        try
        {
            try { dispatcher?.Dispose(); Stop(worker); }
            finally
            {
                StopWindowCapture();
                Stop(fixture);
            }
        }
        catch (Exception ex)
        {
            if (failure == null)
            {
                failure = ex;
                stage = "cleanup";
            }
        }
        finally
        {
            quiescent = !childJoinFailed;
            try
            {
                timing = measurements.Snapshot(childTimings, acknowledged, item, quiescent);
                if (quiescent)
                {
                    lifecycle = childTimings.ReadFixtureLifecycle();
                    setValueMarks = childTimings.ReadSetValueMarks();
                    if (armOptions != null) armRecord = childTimings.ReadArm();
                    foreach (var entry in workerDiagnostics)
                    {
                        var failureDetail = ReadDiagnostic(entry.Diagnostic);
                        diagnostics.Add(new { Role = entry.Process == worker ? "worker" : "refusal_probe",
                            Failure = failureDetail, ForegroundWindows = ProjectWindows(failureDetail?.Foreground?.Windows) });
                    }
                    if (observe) controls = childTimings.Controls.Project(handle => windowLog?.Alias(handle));
                }
            }
            finally
            {
                foreach (var entry in workerDiagnostics) entry.Diagnostic.Dispose();
                childTimings.Dispose();
                worker?.Dispose();
                fixture?.Dispose();
                foreach (var signal in signals.Values) signal.Dispose();
            }
        }

        JsonElement? reconciliation = failure != null && quiescent ? Inspect() : null;
        if (failure != null)
            Console.Error.WriteLine($"scenario={scenario} stage={stage} ordinal={item} acknowledged={acknowledged}/{count} quiescent={quiescent}");
        try
        {
            var summary = new
            {
                Schema = 4, BuildCommit = commit, Environment = hosted ? "hosted" : "windows11-lab",
                OsBuild = Environment.OSVersion.Version.ToString(), Scenario = scenario,
                Status = failure == null ? "pass" : failure is ArmInconclusive or ForegroundNotReady ? "inconclusive" : "fail", Count = count, Acknowledged = acknowledged, ElapsedMs = elapsedMs,
                Failure = failure == null ? null : new
                {
                    Stage = stage, Ordinal = item == 0 ? (int?)null : item, Type = failure.GetType().Name,
                    Hresult = $"0x{failure.HResult:X8}",
                    Deadline = (failure as DeadlineExpired)?.Budget, JournalPhase = measurements.ActiveJournalPhase,
                },
                Quiescent = quiescent, PartialReconciliation = reconciliation,
                PartialInspection = failure == null ? null : !quiescent ? "skipped_not_quiescent" :
                    reconciliation == null ? "unavailable" : "observed",
                Timing = timing,
                Activation = new
                {
                    Fixture = lifecycle,
                    AfterReady = afterReady,
                    BeforeDispatch = dispatchForeground is { } dispatch
                        ? new { dispatch.Ordinal, dispatch.ReadyWindowMatchesBinding, dispatch.Sample } : null,
                    OnSupervisorFailure = onSupervisorFailure,
                    StartupOwner = new
                    {
                        Launch = ownerAtLaunch, AfterReady = ownerAfterReady, BeforeDispatch = ownerBeforeDispatch,
                        OnFailure = ownerOnFailure, Context = launcherContext,
                        Note = "report-only; closed owner classes only; no process identifiers or names; not a cause",
                    },
                },
                WindowEvents = new
                {
                    Capture = windowLog == null ? new WindowEventReport(CaptureStatus.NotStarted, false, 0, 0, false, [], []) :
                        windowCapture?.Report() ?? windowLog.Report(CaptureStatus.Unavailable, false),
#if READBACK_TRACE
                    Controls = controls, PreCleanupExit = preCleanup,
#endif
                    SetValue = quiescent ? setValueMarks : null,
                    SetValueStatus = quiescent ? "read_after_join" : "skipped_not_quiescent",
                    Limits = new { Events = WindowEventLog.MaxEvents, Aliases = WindowEventLog.MaxAliases },
                    Timestamps = "run_clock_us; events are hook delivery time and lookups are later independent queries, not state at event time",
                },
                WorkerDiagnostics = diagnostics,
                WorkerDiagnosticStatus = quiescent ? "read_after_join" : "skipped_not_quiescent",
                EmergencyStop = stopEvidence,
                Arm = armOptions == null ? null : ArmReport(armRecord),
                Admission = AdmissionReport(),
            };
            var options = new JsonSerializerOptions
            {
                WriteIndented = true, PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
                Converters = { new JsonStringEnumConverter(JsonNamingPolicy.SnakeCaseLower) },
            };
            string report = JsonSerializer.Serialize(summary, options);
            string name = $"{scenario}-{count}.json";
            File.WriteAllText(Path.Combine(run, name), report);
            if (output != null) File.WriteAllText(Path.Combine(output, name), report);
        }
        catch (Exception ex) when (failure != null)
        {
            Console.Error.WriteLine($"evidence_write_failed={ex.GetType().Name}");
        }
        if (failure != null) ExceptionDispatchInfo.Capture(failure).Throw();
    }
}
