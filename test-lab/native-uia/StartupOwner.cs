using System.Diagnostics;
using System.Runtime.InteropServices;

// Narrow startup observation: who owns the foreground window around fixture launch.
// It separates "the launcher's own console/terminal chain", "the fixture" and "some other
// process" without serializing any PID, handle, image name or title. Report-only: it
// never feeds an admission decision and never touches focus.
enum ForegroundOwner { None, Fixture, Worker, SupervisorSelf, ConsoleWindow, SupervisorAncestor, Other, Unavailable }
sealed record OwnerSample(long ElapsedUs, ForegroundOwner Owner);
sealed record LauncherContext(bool ConsoleWindowPresent, int AncestorCount, bool? SameSessionAsFixture);

static class StartupOwner
{
    public const int MaxAncestors = 8;

    // Pure so the mapping is testable without a desktop. Order matters: the console
    // window is checked by handle before any process lookup.
    internal static ForegroundOwner Classify(nint foreground, nint consoleWindow, Func<nint, uint?> owner,
        uint self, uint? fixture, uint? worker, IReadOnlySet<uint> ancestors)
    {
        if (foreground == 0) return ForegroundOwner.None;
        if (consoleWindow != 0 && foreground == consoleWindow) return ForegroundOwner.ConsoleWindow;
        uint? pid = owner(foreground);
        if (pid == null) return ForegroundOwner.Unavailable;
        if (pid == fixture) return ForegroundOwner.Fixture;
        if (pid == worker) return ForegroundOwner.Worker;
        if (pid == self) return ForegroundOwner.SupervisorSelf;
        return ancestors.Contains(pid.Value) ? ForegroundOwner.SupervisorAncestor : ForegroundOwner.Other;
    }

    // Parent chain, bounded. A parent is accepted only if it started before its child,
    // which rejects a reused PID; any unknown start time ends the walk.
    internal static IReadOnlySet<uint> Ancestors(uint self, Func<uint, uint?> parent, Func<uint, DateTime?> started)
    {
        var chain = new HashSet<uint>();
        uint current = self;
        while (chain.Count < MaxAncestors)
        {
            uint? next = parent(current);
            if (next == null || next == 0 || next == self || chain.Contains(next.Value)) break;
            DateTime? childStart = started(current), parentStart = started(next.Value);
            if (childStart == null || parentStart == null || parentStart >= childStart) break;
            chain.Add(next.Value);
            current = next.Value;
        }
        return chain;
    }

    public static IReadOnlySet<uint> NativeAncestors() =>
        Ancestors((uint)Environment.ProcessId, ParentOf, StartOf);

    public static nint ConsoleWindow() => GetConsoleWindow();

    public static OwnerSample Observe(IReadOnlySet<uint> ancestors, uint? fixture, uint? worker, Func<long> elapsedUs)
    {
        nint foreground = GetForegroundWindow();
        long at = elapsedUs();
        return new(at, Classify(foreground, GetConsoleWindow(), ForegroundGuard.Owner, (uint)Environment.ProcessId,
            fixture, worker, ancestors));
    }

    public static bool? SameSession(uint? other)
    {
        try
        {
            return other != null && ProcessIdToSessionId((uint)Environment.ProcessId, out uint a) &&
                ProcessIdToSessionId(other.Value, out uint b) ? a == b : null;
        }
        catch { return null; }
    }

    static DateTime? StartOf(uint pid)
    {
        try { using var p = Process.GetProcessById((int)pid); return p.StartTime; }
        catch { return null; }
    }

    static uint? ParentOf(uint pid)
    {
        nint snapshot = CreateToolhelp32Snapshot(0x2, 0);
        if (snapshot == -1) return null;
        try
        {
            var entry = new ProcessEntry { Size = (uint)Marshal.SizeOf<ProcessEntry>() };
            for (bool ok = Process32First(snapshot, ref entry); ok; ok = Process32Next(snapshot, ref entry))
                if (entry.ProcessId == pid) return entry.ParentProcessId;
            return null;
        }
        finally { CloseHandle(snapshot); }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct ProcessEntry
    {
        public uint Size, Usage, ProcessId;
        public nint DefaultHeapId;
        public uint ModuleId, Threads, ParentProcessId;
        public int PriorityClassBase;
        public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string ExeFile;
    }

    [DllImport("user32.dll")] static extern nint GetForegroundWindow();
    [DllImport("kernel32.dll")] static extern nint GetConsoleWindow();
    [DllImport("kernel32.dll")] static extern bool ProcessIdToSessionId(uint pid, out uint session);
    [DllImport("kernel32.dll", SetLastError = true)] static extern nint CreateToolhelp32Snapshot(uint flags, uint pid);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32First(nint snapshot, ref ProcessEntry entry);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32Next(nint snapshot, ref ProcessEntry entry);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(nint handle);
}
