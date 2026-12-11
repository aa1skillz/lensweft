using System.ComponentModel;
using System.Security.Cryptography;
using System.Text.Json;
using System.Diagnostics;
using System.Runtime.InteropServices;

// A grant exists only in this trusted synthetic lab session, after durable intent.
sealed record StopGrant(string Run, string Worker, long Epoch, string Receipt)
{
    public string TokenName(int pid, SaveRequest request)
    {
        var binding = JsonSerializer.SerializeToUtf8Bytes(new { Run, Worker, Epoch, Receipt, pid, request.Employee, request.Amount });
        return $@"Local\Lensweft-grant-{Convert.ToHexString(SHA256.HashData(binding))}";
    }
}

sealed class WorkerFence(string nonce, string incarnation) : IDisposable
{
    readonly EventWaitHandle stopped = EventWaitHandle.OpenExisting(EmergencyStop.EventName(nonce));

    public void Accept(SaveRequest request)
    {
        if (request.Grant is not { } grant || grant.Run != nonce || grant.Worker != incarnation ||
            grant.Epoch != 1 || grant.Receipt != request.Receipt ||
            !EventWaitHandle.TryOpenExisting(grant.TokenName(Environment.ProcessId, request), out var token))
            throw new ScopeException(6, "Stale or mismatched lab dispatch grant.");
        using (token)
        {
            // A single kernel wait gives stop priority and consumes one auto-reset
            // token. No coordinator lock spans UIA, pipe I/O or worker shutdown.
            if (WaitHandle.WaitAny([stopped, token], 0) != 1)
                throw new ScopeException(6, "Grant fenced or already spent.");
        }
    }

    public void StallIfRequested(SaveRequest request)
    {
        if (!request.StallBeforeMutation) return;
        using var entered = EventWaitHandle.OpenExisting($"Local\\Lensweft-{nonce}-worker-blocked");
        using var hold = EventWaitHandle.OpenExisting($"Local\\Lensweft-{nonce}-worker-hold");
        entered.Set();
        // Deliberately ignore cooperative cancellation, like a hung native call.
        // The independent service must terminate us before this fault-gate deadline.
        if (!hold.WaitOne(40_000)) throw new TimeoutException("Worker fault gate expired.");
    }

    public void Check()
    {
        if (stopped.WaitOne(0)) throw new ScopeException(6, "Emergency stop latched.");
    }

    public void Dispose() => stopped.Dispose();
}

sealed class EmergencyStop : IDisposable
{
    const uint Hotkey = 0x0312, Timer = 0x0113, Inject = 0x8001, Shutdown = 0x8002;
    const int HotkeyId = 0x4c57;
    // Ctrl+Alt+F10; a registration failure is fatal before dispatch.
    const uint Modifiers = 0x4000 | 0x0002 | 0x0001, VirtualKey = 0x79;
    readonly object gate = new();
    readonly EventWaitHandle stopped;
    readonly ManualResetEventSlim ready = new(false), completed = new(false);
    readonly Thread thread;
    readonly string nonce;
    readonly string incarnation = Guid.NewGuid().ToString("N");
    Process? worker;
    Exception? failure;
    uint threadId;
    long epoch = 1;
    bool latched;
    readonly WorkerJob job = new();
    readonly HashSet<string> issued = new(StringComparer.Ordinal);
    EventWaitHandle? outstanding;
    public string Incarnation => incarnation;
    public double ReceiptToLatchMs { get; private set; }
    public double ReceiptToWorkerExitMs { get; private set; }
    public bool WorkerQuiescent { get; private set; }
    public string Source { get; private set; } = "none";
    public static string EventName(string nonce) => $"Local\\Lensweft-{Guid.ParseExact(nonce, "N"):N}-stop";

    public EmergencyStop(string nonce)
    {
        this.nonce = nonce;
        stopped = new(false, EventResetMode.ManualReset, EventName(nonce));
        thread = new Thread(Loop) { IsBackground = true, Name = "Lensweft lab emergency stop" };
        thread.Start();
        if (!ready.Wait(5000)) throw new TimeoutException("Stop service startup exceeded deadline.");
        if (failure != null)
        {
            Console.Error.WriteLine($"stop_service_start_failed={failure.GetType().Name} win32={(failure as Win32Exception)?.NativeErrorCode}");
            Dispose();
            throw new InvalidOperationException("Emergency hotkey registration failed; dispatch disabled.", failure);
        }
    }

    public void Own(Process process)
    {
        lock (gate)
        {
            if (latched || worker != null) throw new InvalidOperationException("Cannot bind worker to stopped service.");
            job.Assign(process);
            worker = process; // Only the exact Process created by this lab; never a discovered user process.
        }
    }

    public StopGrant Issue(SaveRequest request)
    {
        lock (gate)
        {
            if (Environment.GetEnvironmentVariable("LENSWEFT_DISABLE_NATIVE_DISPATCH") == "1" ||
                latched || worker == null || worker.HasExited || !issued.Add(request.Receipt))
                throw new ScopeException(6, "Lab dispatch fenced.");
            var grant = new StopGrant(nonce, incarnation, epoch, request.Receipt);
            outstanding?.Dispose();
            outstanding = new(true, EventResetMode.AutoReset, grant.TokenName(worker.Id, request), out bool created);
            if (!created) throw new InvalidOperationException("Grant token already exists.");
            return grant;
        }
    }

    public bool IsCurrent(StopGrant grant)
    {
        lock (gate) return !latched && worker != null && !worker.HasExited &&
            grant.Run == nonce && grant.Worker == incarnation && grant.Epoch == epoch;
    }

    public void InjectMessage()
    {
        if (!PostThreadMessage(threadId, Inject, 0, 0)) throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public void WaitStopped(int timeout)
    {
        if (!completed.Wait(timeout)) throw new TimeoutException("Independent stop service exceeded deadline.");
        if (failure != null) throw new InvalidOperationException("Independent stop failed.", failure);
        if (!WorkerQuiescent) throw new InvalidOperationException("Worker exit not proven.");
    }

    void Latch(string source)
    {
        long received = Stopwatch.GetTimestamp();
        Process? owned;
        lock (gate)
        {
            if (latched) return;
            latched = true;
            epoch++;
            stopped.Set(); // Cooperative fence does not touch SQLite, UIA or the coordinator thread.
            owned = worker;
            Source = source;
        }
        ReceiptToLatchMs = Stopwatch.GetElapsedTime(received).TotalMilliseconds;
        try
        {
            // This fixed-purpose worker never spawns children. Do not claim tree
            // quiescence from Process.WaitForExit; production descendants need Job containment.
            if (owned != null && !owned.WaitForExit(100))
            {
                try { owned.Kill(); }
                catch (InvalidOperationException) when (owned.HasExited) { }
                if (!owned.WaitForExit(4900)) throw new TimeoutException("Owned UIA worker did not exit.");
            }
            WorkerQuiescent = true;
            ReceiptToWorkerExitMs = Stopwatch.GetElapsedTime(received).TotalMilliseconds;
        }
        catch (Exception ex) { failure = ex; }
        finally { completed.Set(); }
    }

    void Loop()
    {
        bool registered = false;
        nuint timer = 0;
        try
        {
            threadId = GetCurrentThreadId();
            PeekMessage(out _, 0, 0, 0, 0);
            if (!RegisterHotKey(0, HotkeyId, Modifiers, VirtualKey))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            registered = true;
            timer = SetTimer(0, 0, 50, 0);
            if (timer == 0) throw new Win32Exception(Marshal.GetLastWin32Error());
            ready.Set();
            while (true)
            {
                int result = GetMessage(out var message, 0, 0, 0);
                if (result == -1) throw new Win32Exception(Marshal.GetLastWin32Error());
                if (result == 0 || message.Id == Shutdown) break;
                if (message.Id == Hotkey && message.WParam == HotkeyId) Latch("registered-hotkey");
                if (message.Id == Inject) Latch("injected-message");
                if (message.Id == Timer && message.WParam == timer)
                {
                    bool lost;
                    lock (gate) lost = !latched && worker != null && worker.HasExited;
                    if (lost) Latch("worker-exit");
                }
            }
        }
        catch (Exception ex) { failure = ex; }
        finally
        {
            Latch("service-exit"); // A failed message loop cannot leave admission enabled.
            if (timer != 0) KillTimer(0, timer);
            if (registered) UnregisterHotKey(0, HotkeyId);
            ready.Set();
        }
    }

    public void Dispose()
    {
        if (thread.IsAlive)
        {
            if (!PostThreadMessage(threadId, Shutdown, 0, 0)) throw new Win32Exception(Marshal.GetLastWin32Error());
            if (!thread.Join(6000)) throw new TimeoutException("Stop thread did not exit.");
        }
        outstanding?.Dispose();
        job.Dispose();
        completed.Dispose();
        ready.Dispose();
        stopped.Dispose();
    }

    [StructLayout(LayoutKind.Sequential)]
    struct Message
    {
        public nint Window;
        public uint Id;
        public nuint WParam;
        public nint LParam;
        public uint Time;
        public int X, Y;
        public uint Private;
    }
    [DllImport("user32.dll", SetLastError = true)] static extern nuint SetTimer(nint window, nuint id, uint milliseconds, nint callback);
    [DllImport("user32.dll")] static extern bool KillTimer(nint window, nuint id);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll", SetLastError = true)] static extern bool RegisterHotKey(nint window, int id, uint modifiers, uint key);
    [DllImport("user32.dll")] static extern bool UnregisterHotKey(nint window, int id);
    [DllImport("user32.dll", EntryPoint = "GetMessageW", SetLastError = true)] static extern int GetMessage(out Message message, nint window, uint min, uint max);
    [DllImport("user32.dll", EntryPoint = "PeekMessageW")] static extern bool PeekMessage(out Message message, nint window, uint min, uint max, uint remove);
    [DllImport("user32.dll", EntryPoint = "PostThreadMessageW", SetLastError = true)] static extern bool PostThreadMessage(uint thread, uint message, nuint wParam, nint lParam);
}
