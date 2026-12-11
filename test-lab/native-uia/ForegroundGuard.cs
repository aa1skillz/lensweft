using System.Runtime.InteropServices;

enum ForegroundRelation { NoForeground, ExpectedWindow, OtherFixtureWindow, OtherProcess, OwnerUnavailable, UnboundWindow }
enum ResolvePoint { BeforeSet, BeforeReadback, BeforeSave }
sealed record ForegroundSample(long ElapsedUs, ForegroundRelation Relation);
sealed record ForegroundFailure(ResolvePoint ResolvePoint, long? LastMatchUs, ForegroundSample Refused, ForegroundSample Recheck);

// A single HWND equality decides admission. A second read on the refusal path
// provides evidence of a short transition but cannot change the decision.
sealed class ForegroundGuard(Func<nint> read, Func<nint, uint?> owner, Func<long> elapsedUs)
{
    long? lastMatchUs;

    public void Check(nint expected, uint pid, ResolvePoint point, DiagnosticContext context)
    {
        nint foreground = read();
        long sampledUs = elapsedUs();
        if (foreground == expected)
        {
            lastMatchUs = sampledUs;
            return;
        }

        try
        {
            // Take the second foreground sample before either ownership lookup.
            nint next = read();
            long nextUs = elapsedUs();
            var refused = new ForegroundSample(sampledUs, Classify(foreground, expected, pid, owner));
            var recheck = new ForegroundSample(nextUs, Classify(next, expected, pid, owner));
            context.Foreground = new(point, lastMatchUs, refused, recheck);
        }
        catch { Console.Error.WriteLine("foreground_detail=unavailable"); }
        context.Require(false, UiaReason.ForegroundMismatch);
    }

    public static ForegroundSample Observe(nint expected, uint pid, Func<long> elapsedUs) =>
        Observe(expected, pid, GetForegroundWindow, Owner, elapsedUs);

    static ForegroundSample Observe(nint expected, uint pid, Func<nint> read, Func<nint, uint?> owner, Func<long> elapsedUs)
    {
        nint foreground = read();
        long sampledUs = elapsedUs();
        return new(sampledUs, Classify(foreground, expected, pid, owner));
    }

    static ForegroundRelation Classify(nint foreground, nint expected, uint pid, Func<nint, uint?> owner)
    {
        if (foreground == 0) return ForegroundRelation.NoForeground;
        if (expected == 0) return ForegroundRelation.UnboundWindow;
        if (foreground == expected) return ForegroundRelation.ExpectedWindow;
        uint? observedOwner = owner(foreground);
        return observedOwner == null ? ForegroundRelation.OwnerUnavailable :
            observedOwner == pid ? ForegroundRelation.OtherFixtureWindow : ForegroundRelation.OtherProcess;
    }

    public static ForegroundGuard Native(Func<long> elapsedUs) => new(GetForegroundWindow, Owner, elapsedUs);

    static uint? Owner(nint hwnd) => GetWindowThreadProcessId(hwnd, out uint pid) == 0 ? null : pid;

    [DllImport("user32.dll")]
    static extern nint GetForegroundWindow();

    [DllImport("user32.dll")]
    internal static extern uint GetWindowThreadProcessId(nint hwnd, out uint pid);
}
