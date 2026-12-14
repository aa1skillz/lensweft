using System.Runtime.InteropServices;
using System.Text.Json.Serialization;

enum ForegroundRelation { NoForeground, ExpectedWindow, OtherFixtureWindow, OtherProcess, OwnerUnavailable, UnboundWindow }
enum ResolvePoint { BeforeSet, BeforeReadback, BeforeSave }
sealed record ForegroundSample(long ElapsedUs, ForegroundRelation Relation);
// Windows holds raw handles for the local worker->supervisor diagnostic map only;
// it is never serialized. The supervisor projects it to per-run aliases.
sealed record ForegroundFailure(ResolvePoint ResolvePoint, long? LastMatchUs, ForegroundSample Refused, ForegroundSample Recheck,
    [property: JsonIgnore] ForegroundWindows? Windows = null);

// A single HWND equality decides admission. A second read on the refusal path
// provides evidence of a short transition but cannot change the decision.
sealed class ForegroundGuard(Func<nint> read, Func<nint, uint?> owner, Func<long> elapsedUs,
    Func<nint, uint, RawLookup>? lookup = null)
{
    long? lastMatchUs;

    public void Check(nint expected, uint pid, ResolvePoint point, DiagnosticContext context, ControlTrace? trace = null)
    {
        nint foreground = read();
        long sampledUs = elapsedUs();
        if (foreground == expected)
        {
            lastMatchUs = sampledUs;
            if (point == ResolvePoint.BeforeReadback) trace?.Guard(context.Ordinal, sampledUs, matched: true);
            return;
        }

        try
        {
            // Take the second foreground sample before either ownership lookup.
            nint next = read();
            long nextUs = elapsedUs();
            var refused = new ForegroundSample(sampledUs, Classify(foreground, expected, pid, owner));
            var recheck = new ForegroundSample(nextUs, Classify(next, expected, pid, owner));
            context.Foreground = new(point, lastMatchUs, refused, recheck,
                Snapshot(foreground, next, expected, pid, refused.Relation, recheck.Relation));
            if (point == ResolvePoint.BeforeReadback) trace?.Guard(context.Ordinal, sampledUs, matched: false);
        }
        catch { Console.Error.WriteLine("foreground_detail=unavailable"); }
        context.Require(false, UiaReason.ForegroundMismatch);
    }

    // Runs only after both foreground samples and both classifications, so it cannot
    // alter the first-sample decision or the second-sample timing. Lookups are
    // independent, separately timestamped queries of fixture-owned handles only;
    // they do not describe state at the moment of either sample.
    ForegroundWindows? Snapshot(nint refusedWindow, nint recheckWindow, nint expected, uint pid,
        ForegroundRelation refused, ForegroundRelation recheck)
    {
        if (lookup == null) return null;
        try
        {
            return new(expected == 0 ? default : lookup(expected, pid),
                refused == ForegroundRelation.OtherFixtureWindow ? lookup(refusedWindow, pid) : null,
                recheck == ForegroundRelation.OtherFixtureWindow ? lookup(recheckWindow, pid) : null,
                refusedWindow == recheckWindow);
        }
        catch { return null; }
    }

    public static ForegroundSample Observe(nint expected, uint pid, Func<long> elapsedUs) =>
        Observe(expected, pid, GetForegroundWindow, Owner, elapsedUs);

    internal static ForegroundSample Observe(nint expected, uint pid, Func<nint> read, Func<nint, uint?> owner, Func<long> elapsedUs)
    {
        nint foreground = read();
        long sampledUs = elapsedUs();
        return new(sampledUs, Classify(foreground, expected, pid, owner));
    }

    internal static ForegroundRelation Classify(nint foreground, nint expected, uint pid, Func<nint, uint?> owner)
    {
        if (foreground == 0) return ForegroundRelation.NoForeground;
        if (expected == 0) return ForegroundRelation.UnboundWindow;
        if (foreground == expected) return ForegroundRelation.ExpectedWindow;
        uint? observedOwner = owner(foreground);
        return observedOwner == null ? ForegroundRelation.OwnerUnavailable :
            observedOwner == pid ? ForegroundRelation.OtherFixtureWindow : ForegroundRelation.OtherProcess;
    }

    public static ForegroundGuard Native(Func<long> elapsedUs) => new(GetForegroundWindow, Owner, elapsedUs,
        (hwnd, pid) => WindowQuery.Query(hwnd, pid, elapsedUs));

    internal static uint? Owner(nint hwnd) => GetWindowThreadProcessId(hwnd, out uint pid) == 0 ? null : pid;

    [DllImport("user32.dll")]
    static extern nint GetForegroundWindow();

    [DllImport("user32.dll")]
    internal static extern uint GetWindowThreadProcessId(nint hwnd, out uint pid);
}
