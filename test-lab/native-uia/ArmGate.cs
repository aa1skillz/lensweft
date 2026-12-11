using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;

// Opt-in one-item lab control. One operator click is the single observation that decides;
// there is no foreground wait loop, retry, re-arm, focus request, sleep or debounce. Any
// outcome other than an observed exact match with the bound HWND ends the run as
// inconclusive before the durable intent, any SetValue or any dispatch.
enum ArmMode { Off, Operator, InjectedControl }
enum ArmReason { Qualified, NotMatching, ArmTimeout, HookUnavailable, BindingUnavailable, NotEnabled }

// Fault, ProbeDisabled, NoClick, WaitCapMs and SuppressCapture exist for hosted controls only.
// WaitCapMs can only shorten the wait; the existing action and run budgets still apply.
sealed record ArmOptions(ArmMode Mode, string? Fault = null, bool ProbeDisabled = false, bool NoClick = false,
    int? WaitCapMs = null, bool SuppressCapture = false);

sealed class ArmInconclusive(ArmReason reason) : Exception(reason.ToString())
{
    public ArmReason Reason { get; } = reason;
}

sealed record ArmEvidence(string Mode, string Outcome, ArmReason? Reason, ForegroundRelation? Relation, bool Qualified,
    long? HooksReadyUs, long? BindingReadyUs, long? EnabledUs, long? ClickUs, int DisabledInjections);

static class ArmDecision
{
    // Qualifies only an observed exact match with the verified binding. An unavailable owner,
    // no foreground, another fixture window, another process or an unbound window never qualifies.
    public static bool Qualifies(ForegroundRelation relation) => relation == ForegroundRelation.ExpectedWindow;
}

sealed partial class Lab
{
    ArmOptions? armOptions;
    ArmReason? armReason;
    ForegroundRelation? armRelation;
    long? hooksReadyUs, bindingReadyUs;

    public void UseArm(ArmOptions options) => armOptions = options;

    ArmInconclusive Inconclusive(ArmReason reason)
    {
        armReason = reason;
        return new(reason);
    }

    // Waits for a fixture signal inside the existing budgets (never resets or extends them).
    // False on expiry of either the remaining action/run budget or the hosted-control cap.
    bool WaitArm(string name)
    {
        var started = Stopwatch.StartNew();
        while (true)
        {
            int slice = 100;
            try { slice = Math.Min(slice, Budget().Milliseconds); }
            catch (DeadlineExpired) { return false; }
            if (armOptions!.WaitCapMs is { } cap)
            {
                double left = cap - started.Elapsed.TotalMilliseconds;
                if (left <= 0) return false;
                slice = (int)Math.Min(slice, Math.Ceiling(left));
            }
            if (signals[name].WaitOne(slice)) return true;
            if (fixture!.HasExited) throw new IOException("Owned process exited before arm.");
        }
    }

    void ArmGate(nint bound)
    {
        var options = armOptions!;
        stage = "arm_ready";
        // Readiness: hooks installed and the exact worker binding established, in that record.
        if (windowCapture is not { Installed: true }) throw Inconclusive(ArmReason.HookUnavailable);
        hooksReadyUs = childTimings.ElapsedUs();
        if (bound == 0 || workerDiagnostics.All(entry => entry.BoundWindow != bound)) throw Inconclusive(ArmReason.BindingUnavailable);
        bindingReadyUs = childTimings.ElapsedUs();

        if (options.Mode == ArmMode.InjectedControl && options.ProbeDisabled)
        {
            // A click before enablement must be ignored by a disabled button.
            stage = "arm_probe_disabled";
            signals["arm-inject"].Set();
            if (!WaitArm("arm-ack") || signals["armed"].WaitOne(0)) throw Inconclusive(ArmReason.NotEnabled);
        }
        stage = "arm_enable";
        signals["arm-enable"].Set();
        if (!WaitArm("arm-ack")) throw Inconclusive(ArmReason.NotEnabled);

        stage = "arm_wait";
        if (options.Mode == ArmMode.Operator)
            Console.WriteLine("arm_waiting=true click 'Arm one item' in the synthetic fixture while it is in the foreground");
        else if (!options.NoClick) signals["arm-inject"].Set();
        if (!WaitArm("armed")) throw Inconclusive(ArmReason.ArmTimeout);

        // The single sample taken at the click is the only decision input.
        var arm = childTimings.ReadArm();
        armRelation = ForegroundGuard.Classify(unchecked((nint)arm.ClickForeground), bound, (uint)fixture!.Id, ForegroundGuard.Owner);
        if (!ArmDecision.Qualifies(armRelation.Value)) throw Inconclusive(ArmReason.NotMatching);
        armReason = ArmReason.Qualified;
        stage = "arm_qualified";
    }

    ArmEvidence ArmReport(ArmRecord? record) => new(armOptions!.Mode == ArmMode.Operator ? "operator" : "injected_control",
        armReason == null ? "not_decided" : armReason == ArmReason.Qualified ? "qualified" : "inconclusive", armReason, armRelation,
        armReason == ArmReason.Qualified,
        hooksReadyUs, bindingReadyUs, record?.EnabledUs, record?.ClickUs, record?.DisabledInjections ?? 0);

    // Hosted controls: evidence that an inconclusive run left no intent and no target row.
    public (int? Rows, bool IntentStoreCreated) ZeroEffectEvidence()
    {
        int? rows = null;
        try
        {
            using var query = Start(Path.Combine(bundle, "fixture/LensweftQa.exe"), ["--store", store, "--query-record", "000001"], journal: true);
            var output = query.StandardOutput.ReadToEndAsync();
            if (query.WaitForExit(10_000) && query.ExitCode == 0)
                using (var json = System.Text.Json.JsonDocument.Parse(output.GetAwaiter().GetResult()))
                    rows = json.RootElement.GetProperty("Count").GetInt32();
            else Stop(query);
        }
        catch { rows = null; }
        // The journal store is created by the first durable intent; only the fixture store and
        // the evidence summaries may exist after an inconclusive run.
        bool intent = Directory.GetFileSystemEntries(run).Any(path =>
            Path.GetFileName(path) != "store" && !path.EndsWith(".json", StringComparison.OrdinalIgnoreCase));
        return (rows, intent);
    }
}
