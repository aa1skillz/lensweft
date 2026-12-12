using System.Diagnostics;
using System.IO;
using System.Text.Json;

sealed partial class Lab
{
    // This child owns the dispatcher, its job handle and the worker input pipe.
    // The outer harness owns the fixture and can observe it after this process dies.
    public static void FaultCoordinator(string nonce, string target, string ticks, string window,
        string mode, string diagnostic, string directory)
    {
        using var stop = new EmergencyStop(nonce);
        using var child = Start(Environment.ProcessPath!, ["--stop-worker", target, ticks, window,
            mode, nonce, stop.Incarnation, diagnostic], input: true);
        stop.Own(child);
        const string employee = "000001", amount = "1250.50";
        using var journal = Start(Path.Combine(AppContext.BaseDirectory, "../lensweft-journal.exe"),
            ["uia-intent", directory, Path.Combine(directory, "store"), employee, amount, "--durable-grant"], journal: true);
        var receipt = journal.StandardOutput.ReadToEndAsync();
        var error = journal.StandardError.ReadToEndAsync();
        if (!journal.WaitForExit(5000))
        {
            journal.Kill();
            throw new TimeoutException("Intent deadline.");
        }
        if (!Task.WaitAll([receipt, error], TimeSpan.FromSeconds(2))) throw new TimeoutException("Intent output deadline.");
        if (journal.ExitCode != 0 || !receipt.IsCompletedSuccessfully || receipt.Result.Trim() is not { Length: 32 } id ||
            !id.All(Uri.IsHexDigit)) throw new InvalidDataException("Intent failed.");
        var request = new SaveRequest(employee, amount, id, Journal: directory);
        var grant = stop.Issue(request);
        Console.WriteLine(child.Id);
        Console.Out.Flush();
        if (Console.In.ReadLineAsync().WaitAsync(TimeSpan.FromSeconds(30)).GetAwaiter().GetResult() != "dispatch")
            throw new InvalidDataException("Fault barrier closed.");
        child.StandardInput.WriteLineAsync(JsonSerializer.Serialize(request with { Grant = grant }))
            .WaitAsync(TimeSpan.FromSeconds(2)).GetAwaiter().GetResult();
        if (!child.WaitForExit(30_000)) throw new TimeoutException("Coordinator fault deadline.");
    }

    public void RunCoordinatorLoss(bool accepted)
    {
        LaunchFixture("000001");
        item = 1;
        stage = "coordinator_fault_launch";
        var hwnd = fixture!.MainWindowHandle;
        string token = Guid.NewGuid().ToString("N");
        var diagnostic = new WorkerDiagnostic(token, create: true);
        using var coordinator = Start(Environment.ProcessPath!, ["--fault-coordinator", nonce, fixture.Id.ToString(),
            fixture.StartTime.ToUniversalTime().Ticks.ToString(), hwnd.ToInt64().ToString(),
            hosted ? "hosted" : "lab", token, run], input: true, journal: true);
        try
        {
            string? line = coordinator.StandardOutput.ReadLineAsync()
                .WaitAsync(TimeSpan.FromMilliseconds(Budget().Milliseconds)).GetAwaiter().GetResult();
            worker = Process.GetProcessById(int.Parse(line ?? throw new IOException("Coordinator exited.")));
            // Pin the process handle before the crash. This harness never owns the job.
            _ = worker.SafeHandle;
            workerDiagnostics.Add((worker, diagnostic, hwnd));
            if (accepted)
            {
                coordinator.StandardInput.WriteLineAsync("dispatch").WaitAsync(TimeSpan.FromSeconds(2)).GetAwaiter().GetResult();
                Wait("entered");
            }
            stage = "coordinator_loss";
            coordinator.Kill(); // Only this process. Windows must retire the worker independently.
            JoinInBudget(coordinator);
            if (!worker.WaitForExit(Math.Min(5000, Budget().Milliseconds)) || fixture.HasExited)
                throw new InvalidDataException("Coordinator loss did not isolate worker from target.");
            if (signals["ack"].WaitOne(0)) throw new InvalidDataException("Unexpected business acknowledgement.");
            // Leave the accepted Save behind its target barrier across a bounded
            // quiescence wait. Only the verifier can resolve the durable intent.
            if (fixture.WaitForExit(100)) throw new InvalidDataException("Expected live target at deadline.");
            string? successor = ReconcileStopped(accepted, flushed: false);
            if (successor != null) DispatchSuccessor(successor);
            stopEvidence = new { coordinator_lost = true, worker_quiescent = true, target_alive_after_loss = true,
                target_accepted = accepted, rows = 1, replay_refused = true,
                successor_dispatched = successor != null };
        }
        finally
        {
            Stop(coordinator);
            // Execute reads this diagnostic after joining, then disposes it.
            if (workerDiagnostics.Count == 0) diagnostic.Dispose();
        }
    }

    // The lost coordinator never dispatched, so its durable grant was never
    // redeemed. Run the one authorized generation-2 attempt end to end against a
    // fresh fixture on the same store, then prove the fresh verifier sees exactly
    // one row bound to the successor and that no further successor exists.
    void DispatchSuccessor(string successor)
    {
        stage = "successor_fixture";
        fixture!.Dispose();
        // The generation-1 worker was retired with its coordinator and proven
        // exited above. Release it so the waits below watch only this attempt's
        // processes; otherwise the fixture readiness wait sees the old exit.
        worker = null;
        LaunchFixture("000001");
        LaunchOwnedWorker(fixture!.Id, fixture.StartTime.ToUniversalTime().Ticks, fixture.MainWindowHandle);
        stage = "successor_dispatch";
        Send(worker!, new SaveRequest("000001", "1250.50", successor));
        Wait("entered");
        signals["permit-write"].Set();
        Wait("flushed");
        signals["release"].Set();
        Wait("ack");
        acknowledged = 1;
        stage = "successor_quiescence";
        if (!fixture.CloseMainWindow()) throw new IOException("Fixture refused to close.");
        JoinInBudget(fixture);
        if (fixture.ExitCode != 0) throw new IOException("Fixture did not exit cleanly.");
        stage = "successor_reconciliation";
        for (int pass = 1; pass <= 2; pass++)
        {
            string report = Journal(0, "uia-recover", run, store);
            File.WriteAllText(Path.Combine(run, $"successor-recovery-{pass}.json"), report);
            using var json = JsonDocument.Parse(report);
            var result = json.RootElement;
            if (result.GetProperty("rows").GetInt32() != 1 || result.GetProperty("verified").GetInt32() != 1 ||
                result.GetProperty("intents").GetInt32() != 1 || result.GetProperty("duplicates").GetInt32() != 0 ||
                result.GetProperty("unexpected_rows").GetInt32() != 0 || result.GetProperty("attention").GetArrayLength() != 0)
                throw new InvalidDataException("Successor reconciliation disagrees with authoritative target.");
        }
        Journal(3, "uia-retry", run, store, "000001", "lab", "second successor");
    }
}
