using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text.Json;
using Microsoft.Win32;

static class Program
{
    [MTAThread]
    static int Main(string[] args)
    {
        try
        {
            if (args is ["--worker", var pid, var ticks, var window, var mode] && mode is "lab" or "hosted")
            {
                Adapter.Run(int.Parse(pid), long.Parse(ticks), (nint)long.Parse(window), mode == "lab");
                return 0;
            }
            bool hosted = args.Contains("--hosted");
            var inputs = args.Where(a => a != "--hosted").ToArray();
            int count = inputs.Length == 0 ? 1 : int.Parse(inputs.Single());
            if (count is not (1 or 100 or 1000)) throw new ArgumentException("Use 1, 100 or 1000.");
            string product = (string?)Registry.GetValue(
                @"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\ProductOptions", "ProductType", "") ?? "";
            using var self = Process.GetCurrentProcess();
            Console.WriteLine($"environment={(hosted ? "hosted" : "windows11-lab")} OS={Environment.OSVersion.Version} product={product} session={self.SessionId} count={count}");
            if (!hosted && (!OperatingSystem.IsWindowsVersionAtLeast(10, 0, 22000) ||
                product != "WinNT" || self.SessionId == 0 || !Environment.UserInteractive))
                throw new InvalidOperationException("Windows 11 interactive client session required.");
            using (var lab = new Lab(hosted, count))
                lab.Run();
            if (count == 1)
            {
                using var late = new Lab(hosted, 1);
                late.Run(lateWrite: true);
                using var ambiguous = new Lab(hosted, 1);
                ambiguous.RejectAmbiguous();
            }
            Console.WriteLine($"PASS {(hosted ? "hosted Windows" : "interactive Windows 11")} native UIA recovery count={count}");
            return 0;
        }
        catch (ScopeException ex)
        {
            Console.Error.WriteLine($"Scope refused: {ex.Message}");
            return ex.Code;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"FAIL {ex.GetType().Name}: {ex.Message}");
            return 1;
        }
    }
}

sealed class Lab : IDisposable
{
    readonly bool hosted;
    readonly int count;
    readonly string bundle = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, ".."));
    readonly string nonce = Guid.NewGuid().ToString("N");
    readonly string run;
    readonly string store;
    readonly Dictionary<string, EventWaitHandle> signals = new();
    readonly Stopwatch runClock = Stopwatch.StartNew();
    readonly Stopwatch action = new();
    Process? fixture;
    Process? worker;

    public Lab(bool hosted, int count)
    {
        this.hosted = hosted;
        this.count = count;
        run = Directory.CreateTempSubdirectory("Lensweft-Uia-").FullName;
        store = Path.Combine(run, "store");
        Console.WriteLine($"evidence={run} commit={File.ReadAllText(Path.Combine(bundle, "BUILD_COMMIT")).Trim()}");
        foreach (var name in new[] { "ready", "entered", "permit-write", "flushed", "release", "ack" })
            signals.Add(name, new EventWaitHandle(false, EventResetMode.AutoReset, $"Local\\Lensweft-{nonce}-{name}"));
    }

    int Remaining()
    {
        int ms = (int)Math.Min(30_000 - action.Elapsed.TotalMilliseconds,
            TimeSpan.FromMinutes(20).TotalMilliseconds - runClock.Elapsed.TotalMilliseconds);
        if (ms <= 0) throw new TimeoutException("Action or run deadline expired.");
        return ms;
    }

    static Process Start(string exe, string[] args, bool input = false, bool output = false)
    {
        var info = new ProcessStartInfo(exe) { UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = input, RedirectStandardOutput = output };
        foreach (var arg in args) info.ArgumentList.Add(arg);
        return Process.Start(info) ?? throw new IOException($"Could not start {Path.GetFileName(exe)}.");
    }

    static void Stop(Process? process)
    {
        if (process == null || process.HasExited) return;
        process.Kill(entireProcessTree: true);
        if (!process.WaitForExit(5000)) throw new TimeoutException("Owned process did not exit.");
    }

    string Journal(int expected, params string[] args)
    {
        using var process = Start(Path.Combine(bundle, "lensweft-journal.exe"), args, output: true);
        try
        {
            var output = process.StandardOutput.ReadToEndAsync();
            if (!process.WaitForExit(Remaining())) throw new TimeoutException($"Journal {args[0]} timed out.");
            if (process.ExitCode != expected) throw new IOException($"Journal {args[0]} exited {process.ExitCode}: {output.GetAwaiter().GetResult()}");
            return output.GetAwaiter().GetResult().Trim();
        }
        finally { Stop(process); }
    }

    void Wait(string name, bool requireWorker = true)
    {
        while (!signals[name].WaitOne(Math.Min(100, Remaining())))
        {
            if (fixture!.HasExited || (requireWorker && (worker?.HasExited ?? false)))
                throw new IOException($"Owned process exited before {name}.");
        }
    }

    void LaunchFixture(string lastKey, bool ambiguous = false)
    {
        action.Restart();
        var args = new List<string> { "--store", store, "--uia-lab", nonce, lastKey };
        if (ambiguous) args.Add("--ambiguous-window");
        fixture = Start(Path.Combine(bundle, "fixture/LensweftQa.exe"), args.ToArray());
        Wait("ready");
    }

    Process LaunchWorker(int pid, long ticks, nint window) =>
        Start(Environment.ProcessPath!, ["--worker", pid.ToString(),
            ticks.ToString(CultureInfo.InvariantCulture), window.ToInt64().ToString(CultureInfo.InvariantCulture),
            hosted ? "hosted" : "lab"], input: true);

    void Send(Process child, SaveRequest request)
    {
        child.StandardInput.WriteLineAsync(JsonSerializer.Serialize(request))
            .WaitAsync(TimeSpan.FromMilliseconds(Remaining())).GetAwaiter().GetResult();
    }

    void ExpectRefusal(Process denied, SaveRequest request, int expected)
    {
        using (denied)
        {
            try
            {
                // A worker with an invalid process identity may already have
                // rejected its binding before it opens the input pipe.
                try { Send(denied, request); }
                catch (IOException) when (expected == 3) { }
                if (!denied.WaitForExit(Remaining()) || denied.ExitCode != expected)
                    throw new IOException($"Worker failed to reject binding with code {expected}.");
            }
            finally { Stop(denied); }
        }
    }

    public void RejectAmbiguous()
    {
        const string key = "000001";
        LaunchFixture(key, ambiguous: true);
        var request = new SaveRequest(key, "1250.50", Journal(0, "uia-intent", run, store, key, "1250.50"));
        long ticks = fixture!.StartTime.ToUniversalTime().Ticks;
        nint hwnd = fixture.MainWindowHandle;
        ExpectRefusal(LaunchWorker(fixture.Id, ticks, hwnd), request, 4);
        Stop(fixture);
        string report = Journal(2, "uia-recover", run, store);
        using var json = JsonDocument.Parse(report);
        if (json.RootElement.GetProperty("rows").GetInt32() != 0 ||
            json.RootElement.GetProperty("attention")[0].GetProperty("reason").GetString() != "absent")
            throw new InvalidDataException("Ambiguous scope changed the target.");
        Console.WriteLine($"ambiguous_window_refused=true {report}");
    }

    public void Run(bool lateWrite = false)
    {
        var employees = File.ReadLines(Path.Combine(bundle, "employee-amount.tsv")).Skip(1)
            .Take(count).Select(row => row.Split('\t')).ToArray();
        if (employees.Length != count || employees.Any(r => r.Length != 2) ||
            employees.Select(r => r[0]).Distinct().Count() != count)
            throw new InvalidDataException("Invalid synthetic employee manifest.");

        LaunchFixture(employees[^1][0]);
        long ticks = fixture!.StartTime.ToUniversalTime().Ticks;
        nint hwnd = fixture.MainWindowHandle;
        worker = LaunchWorker(fixture.Id, ticks, hwnd);

        foreach (var row in employees)
        {
            action.Restart();
            string receipt = Journal(0, "uia-intent", run, store, row[0], row[1]);
            if (receipt.Length != 32 || !receipt.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid intent receipt.");
            var request = new SaveRequest(row[0], row[1], receipt);
            if (lateWrite)
            {
                ExpectRefusal(LaunchWorker(Environment.ProcessId, ticks, hwnd), request, 3);
                ExpectRefusal(LaunchWorker(fixture.Id, ticks, 0), request, 5);
            }
            Send(worker, request);
            if (row[0] != employees[^1][0])
            {
                Wait("ack");
                continue;
            }
            // Keep the target in its handler before writing. A fresh verifier
            // must leave all intents uncertain while the target can still commit.
            Wait("entered");
            if (lateWrite) Stop(worker);
            string live = Journal(2, "uia-recover", run, store);
            using var liveReport = JsonDocument.Parse(live);
            var attention = liveReport.RootElement.GetProperty("attention");
            if (attention.GetArrayLength() != count ||
                attention.EnumerateArray().Any(a => a.GetProperty("reason").GetString() != "target_unavailable"))
                throw new InvalidDataException("A live target supplied conclusive evidence.");
            signals["permit-write"].Set();
            Wait("flushed", requireWorker: !lateWrite);
            if (signals["ack"].WaitOne(0) || worker.HasExited != lateWrite) throw new IOException("Invalid pre-ack fault boundary.");
            Stop(worker);
            if (fixture.HasExited) throw new IOException("Target died with worker.");
            Console.WriteLine($"worker_exited=true target_alive=true fault={(lateWrite ? "before_late_write" : "after_flush")} before_ack=true employee={row[0]}");
            signals["release"].Set();
            if (!signals["ack"].WaitOne(Remaining())) throw new TimeoutException("Target failed to finish its handler.");
        }

        if (!fixture.CloseMainWindow() || !fixture.WaitForExit(Remaining()) || fixture.ExitCode != 0)
            throw new IOException("Target did not close cleanly.");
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

    public void Dispose()
    {
        try { Stop(worker); }
        finally
        {
            try { Stop(fixture); }
            finally
            {
                worker?.Dispose();
                fixture?.Dispose();
                foreach (var signal in signals.Values) signal.Dispose();
            }
        }
    }
}
