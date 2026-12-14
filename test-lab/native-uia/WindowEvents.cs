using System.Runtime.InteropServices;

// Bounded, fixture-process-scoped window evidence. Diagnostic only: nothing here
// admits, retries or acknowledges an operation, requests focus, or sleeps.
// Raw HWND values live only in memory (and the worker's local diagnostic map);
// published evidence carries per-run aliases, closed enums and run-relative
// microseconds, never titles, PID, class names or raw handles.
enum WindowEventKind { Foreground, Create, Destroy, Show, Hide }
enum WindowLinkKind { Unknown, None, Self, Main, OtherFixture, Outside }
enum CaptureStatus { NotStarted, Captured, Unavailable }
enum RawLinkKind { Unknown, None, Fixture, Outside }

// Relationship of a root/owner handle to the observed fixture window.
sealed record WindowLink(WindowLinkKind Kind, int? Alias = null);

// A later query, NOT atomic state at event time. LookupUs is when the query started.
sealed record WindowObservation(long LookupUs, bool? Exists, bool? Visible, WindowLink Root, WindowLink Owner);

// ObservedUs is hook delivery time on the run clock, not the exact event time.
sealed record WindowEventSample(int Sequence, WindowEventKind Kind, int Alias, long ObservedUs, WindowObservation? Lookup);
sealed record WindowAlias(int Alias, bool Preexisting, bool Main);
sealed record WindowSnapshot(int? Alias, WindowObservation Observation);
sealed record WindowEventReport(CaptureStatus Status, bool Truncated, int DroppedEvents, int DroppedAliasEvents,
    bool HooksReleased, IReadOnlyList<WindowAlias> Aliases, IReadOnlyList<WindowEventSample> Events);

// Raw (in-memory only) result of one query. Handles of windows outside the
// fixture process are zeroed before they can be stored or published.
readonly record struct RawLookup(long Hwnd, long LookupUs, bool Exists, bool Visible,
    long Root, RawLinkKind RootKind, long Owner, RawLinkKind OwnerKind);

// Raw handles stay [JsonIgnore]d on the carrying record; see ForegroundFailure.
sealed record ForegroundWindows(RawLookup Expected, RawLookup? Refused, RawLookup? Recheck, bool RefusedEqualsRecheck);

static class WindowQuery
{
    const uint GaRoot = 2, GwOwner = 4;
    [DllImport("user32.dll")] static extern bool IsWindow(nint hwnd);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(nint hwnd);
    [DllImport("user32.dll")] static extern nint GetAncestor(nint hwnd, uint flags);
    [DllImport("user32.dll")] static extern nint GetWindow(nint hwnd, uint command);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(nint hwnd, out uint pid);
    [DllImport("user32.dll")] static extern nint GetDesktopWindow();

    // True for a top-level window, false for a child or message-only window, null if
    // the window is already gone (a late-delivered event for a short-lived window).
    // Foreground and owned-window relationships concern top-level windows; per-control
    // child churn would only exhaust the event cap.
    public static bool? TopLevel(nint hwnd)
    {
        nint parent = GetAncestor(hwnd, 1);
        return parent == 0 ? null : parent == GetDesktopWindow();
    }

    // Each call is an independent lookup; relationships can change between them.
    public static RawLookup Query(nint hwnd, uint pid, Func<long> elapsedUs)
    {
        long at = elapsedUs();
        bool exists = IsWindow(hwnd);
        bool visible = exists && IsWindowVisible(hwnd);
        nint root = exists ? GetAncestor(hwnd, GaRoot) : 0;
        nint owner = exists ? GetWindow(hwnd, GwOwner) : 0;
        var (rootHandle, rootKind) = !exists || root == 0 ? (0, RawLinkKind.Unknown) : Classify(root, pid);
        var (ownerHandle, ownerKind) = !exists ? (0, RawLinkKind.Unknown) : owner == 0 ? (0, RawLinkKind.None) : Classify(owner, pid);
        return new(hwnd, at, exists, visible, rootHandle, rootKind, ownerHandle, ownerKind);
    }

    static (long, RawLinkKind) Classify(nint handle, uint pid) =>
        GetWindowThreadProcessId(handle, out uint owner) == 0 ? (0, RawLinkKind.Unknown) :
        owner == pid ? (handle, RawLinkKind.Fixture) : (0, RawLinkKind.Outside);
}

// Fixed 64-event / 16-alias caps with explicit flags. Aliases are by handle value:
// a recycled handle value is indistinguishable from the earlier window.
sealed class WindowEventLog
{
    public const int MaxEvents = 64, MaxAliases = 16;
    readonly object gate = new();
    readonly Dictionary<long, int> aliases = new();
    readonly List<WindowAlias> aliasList = new();
    readonly List<WindowEventSample> events = new();
    readonly long main;
    int dropped, droppedAlias;
    bool closed, aliasLoss;

    readonly bool includeChildForeground;
    public bool NeedsTopLevelCheck(WindowEventKind kind) =>
        kind != WindowEventKind.Destroy && !(includeChildForeground && kind == WindowEventKind.Foreground);

    public WindowEventLog(nint mainWindow, bool includeChildForeground = false)
    {
        this.includeChildForeground = includeChildForeground;
        main = mainWindow;
        if (main != 0) AliasLocked(main, preexisting: true, isMain: true);
    }

    public int? Alias(long hwnd, bool preexisting = false)
    {
        lock (gate) return AliasLocked(hwnd, preexisting, false);
    }

    int? AliasLocked(long hwnd, bool preexisting, bool isMain)
    {
        if (hwnd == 0) return null;
        if (aliases.TryGetValue(hwnd, out int known)) return known;
        if (aliasList.Count >= MaxAliases)
        {
            // Includes preexisting aliases, control marks and lookup links with no event to count.
            if (includeChildForeground) aliasLoss = true;
            return null;
        }
        int alias = aliasList.Count;
        aliases.Add(hwnd, alias);
        aliasList.Add(new(alias, preexisting, isMain));
        return alias;
    }

    public void Close() { lock (gate) closed = true; }

    // Called on the hook thread. A destroyed handle gets no lookup: its
    // relationships are unknown by construction.
    public void Record(WindowEventKind kind, nint hwnd, long observedUs, Func<nint, RawLookup>? query)
    {
        lock (gate)
        {
            if (closed || hwnd == 0) return;
            int? alias;
            if (kind == WindowEventKind.Destroy)
            {
                // Only a window already sighted can be reported; unsighted children are ignored.
                if (!aliases.TryGetValue(hwnd, out int sighted)) return;
                alias = sighted;
            }
            else alias = AliasLocked(hwnd, preexisting: false, isMain: false);
            if (alias == null) { droppedAlias++; return; }
            if (events.Count >= MaxEvents) { dropped++; return; }
            WindowObservation? lookup = null;
            if (kind != WindowEventKind.Destroy && query != null)
            {
                try { lookup = ProjectLocked(query(hwnd)); }
                catch { lookup = null; }
            }
            events.Add(new(events.Count + 1, kind, alias.Value, observedUs, lookup));
        }
    }

    public WindowSnapshot Snapshot(RawLookup raw)
    {
        lock (gate) return new(AliasLocked(raw.Hwnd, preexisting: false, isMain: false), ProjectLocked(raw));
    }

    WindowObservation ProjectLocked(RawLookup raw) => new(raw.LookupUs, raw.Exists, raw.Exists ? raw.Visible : null,
        Link(raw.Root, raw.RootKind, raw.Hwnd), Link(raw.Owner, raw.OwnerKind, raw.Hwnd));

    WindowLink Link(long handle, RawLinkKind kind, long self) => kind switch
    {
        RawLinkKind.None => new(WindowLinkKind.None),
        RawLinkKind.Outside => new(WindowLinkKind.Outside),
        RawLinkKind.Fixture => new(handle == self ? WindowLinkKind.Self : handle == main ? WindowLinkKind.Main
            : WindowLinkKind.OtherFixture, AliasLocked(handle, false, false)),
        _ => new(WindowLinkKind.Unknown),
    };

    public WindowEventReport Report(CaptureStatus status, bool hooksReleased)
    {
        lock (gate)
            return new(status, aliasLoss || dropped > 0 || droppedAlias > 0, dropped, droppedAlias, hooksReleased,
                [.. aliasList], [.. events]);
    }
}

// One dedicated thread owns the hooks and their message loop. SetWinEventHook is
// scoped to the verified fixture PID and delivered out of context, so the fixture
// is not modified or injected. UnhookWinEvent runs on the installing thread.
sealed class WindowEventCapture
{
    const uint ForegroundEvent = 0x0003, CreateEvent = 0x8000, DestroyEvent = 0x8001, ShowEvent = 0x8002, HideEvent = 0x8003;
    const uint Quit = 0x0012;
    delegate void WinEventProc(nint hook, uint evt, nint hwnd, int idObject, int idChild, uint thread, uint time);
    delegate bool WindowVisitor(nint hwnd, nint parameter);
    [StructLayout(LayoutKind.Sequential)]
    struct Message { public nint Hwnd; public uint Id; public nuint W; public nint L; public uint Time; public int X, Y; }

    [DllImport("user32.dll")] static extern nint SetWinEventHook(uint min, uint max, nint module, WinEventProc proc, uint pid, uint thread, uint flags);
    [DllImport("user32.dll")] static extern bool UnhookWinEvent(nint hook);
    [DllImport("user32.dll")] static extern int GetMessage(out Message message, nint hwnd, uint min, uint max);
    [DllImport("user32.dll")] static extern bool PeekMessage(out Message message, nint hwnd, uint min, uint max, uint remove);
    [DllImport("user32.dll")] static extern nint DispatchMessage(ref Message message);
    [DllImport("user32.dll", SetLastError = true)] static extern bool PostThreadMessage(uint thread, uint message, nuint w, nint l);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, nint parameter);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(nint hwnd, out uint pid);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();

    readonly WindowEventLog log;
    readonly uint pid;
    readonly Func<long> elapsedUs;
    readonly WinEventProc proc; // rooted by this instance until teardown
    readonly ManualResetEventSlim ready = new(false);
    readonly Thread thread;
    readonly object gate = new();
    readonly Action? threadGate; // test-only: holds the thread before it does anything
    uint threadId;
    bool cancelled; // guarded by gate; Stop sets it before it reads threadId
    volatile bool installed, released;
    bool stopped;

    WindowEventCapture(WindowEventLog log, uint pid, Func<long> elapsedUs, Action? threadGate)
    {
        this.threadGate = threadGate;
        this.log = log; this.pid = pid; this.elapsedUs = elapsedUs;
        proc = OnEvent;
        thread = new Thread(Loop) { IsBackground = true, Name = "Lensweft lab window events" };
    }

    public bool Installed => installed;

    // Never throws; an unavailable hook leaves the run outcome unchanged.
    // A thread that starts after Stop (startup timeout) observes `cancelled` and exits
    // before installing hooks; one already past that point is reached by WM_QUIT.
    public static WindowEventCapture? Start(WindowEventLog log, uint pid, Func<long> elapsedUs,
        int startupTimeoutMs = 5000, Action? threadGate = null)
    {
        var capture = new WindowEventCapture(log, pid, elapsedUs, threadGate);
        try
        {
            capture.thread.Start();
            if (!capture.ready.Wait(startupTimeoutMs)) { capture.Stop(); return capture; }
        }
        catch { capture.Stop(); }
        return capture;
    }

    void OnEvent(nint hook, uint evt, nint hwnd, int idObject, int idChild, uint thread, uint time)
    {
        try
        {
            // Window-level events only: no accessible-object or child-item events.
            if (idObject != 0 || idChild != 0) return;
            var kind = evt switch
            {
                ForegroundEvent => WindowEventKind.Foreground, CreateEvent => WindowEventKind.Create,
                DestroyEvent => WindowEventKind.Destroy, ShowEvent => WindowEventKind.Show,
                HideEvent => WindowEventKind.Hide, _ => (WindowEventKind?)null,
            };
            if (kind is not { } known) return;
            if (log.NeedsTopLevelCheck(known) && WindowQuery.TopLevel(hwnd) == false) return;
            log.Record(known, hwnd, elapsedUs(), handle => WindowQuery.Query(handle, pid, elapsedUs));
        }
        catch { /* A hook callback must never throw into native code. */ }
    }

    void Loop()
    {
        nint foreground = 0, objects = 0;
        try
        {
            threadGate?.Invoke();
            lock (gate) { if (cancelled) return; }
            PeekMessage(out _, 0, 0, 0, 0); // create this thread's message queue before publishing its id
            lock (gate)
            {
                threadId = GetCurrentThreadId();
                if (cancelled) return; // Stop ran before the id was visible and cannot post a quit
            }
            foreground = SetWinEventHook(ForegroundEvent, ForegroundEvent, 0, proc, pid, 0, 0);
            objects = SetWinEventHook(CreateEvent, HideEvent, 0, proc, pid, 0, 0);
            installed = foreground != 0 && objects != 0;
            if (installed)
            {
                // Seed after install so no creation falls between the two. Includes hidden
                // top-level windows, which never emit a CREATE we could have observed.
                EnumWindows((handle, _) =>
                {
                    if (GetWindowThreadProcessId(handle, out uint owner) != 0 && owner == pid)
                        log.Alias(handle, preexisting: true);
                    return true;
                }, 0);
            }
            ready.Set();
            if (!installed || IsCancelled()) return;
            while (GetMessage(out var message, 0, 0, 0) > 0) DispatchMessage(ref message);
        }
        catch { installed = false; }
        finally
        {
            bool ok = true;
            if (foreground != 0) ok &= UnhookWinEvent(foreground);
            if (objects != 0) ok &= UnhookWinEvent(objects);
            released = ok;
            ready.Set();
        }
    }

    // Idempotent and bounded. Callbacks after this are ignored by the closed log.
    public void Stop()
    {
        if (stopped) return;
        stopped = true;
        log.Close();
        uint id;
        lock (gate) { cancelled = true; id = threadId; }
        try
        {
            if (id != 0) PostThreadMessage(id, Quit, 0, 0);
            if (thread.IsAlive) thread.Join(2000);
        }
        catch { }
        GC.KeepAlive(proc);
    }

    bool IsCancelled() { lock (gate) return cancelled; }

    // Bounded wait for the hook thread to end; true when it has (or never started).
    public bool WaitForExit(int milliseconds) => !thread.IsAlive || thread.Join(milliseconds);

    public WindowEventReport Report() =>
        log.Report(installed ? CaptureStatus.Captured : CaptureStatus.Unavailable,
            released && !thread.IsAlive);
}
