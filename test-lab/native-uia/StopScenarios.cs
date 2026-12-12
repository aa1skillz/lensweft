using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Text.Json;

static class StopSuite
{
    public static void Run(bool hosted, string? output, int repeats, bool manual)
    {
        CheckGrantRedemption();
        var clock = Stopwatch.StartNew();
        var latches = new List<double>();
        for (int iteration = 1; iteration <= repeats; iteration++)
        foreach (string boundary in new[] { "before-dispatch", "before-write", "after-flush", "blocked-worker", "worker-loss" })
        {
            // Admission bound for the whole suite (CI duration), not a safety bound;
            // see README "Suite admission budget" for the measured basis.
            if (clock.Elapsed > TimeSpan.FromMinutes(25)) throw new DeadlineExpired("stop-suite");
            var lab = new Lab(hosted, 1, output);
            string scenario = $"stop-{boundary}-{iteration:D3}";
            lab.Execute(scenario, () =>
            {
                double latency = lab.RunStop(boundary, manual);
                if (boundary != "worker-loss") latches.Add(latency);
            });
        }
        if (hosted)
        {
            foreach (bool accepted in new[] { false, true })
            {
                var lab = new Lab(true, 1, output);
                lab.Execute(accepted ? "coordinator-loss-after-accept" : "coordinator-loss-before-admission",
                    () => lab.RunCoordinatorLoss(accepted));
            }
        }
        var sorted = latches.Order().ToArray();
        double p95 = sorted[(int)Math.Ceiling(sorted.Length * 0.95) - 1];
        // This is message receipt -> latch, not physical hotkey latency.
        Console.WriteLine($"stop_samples={sorted.Length} receipt_to_latch_p95_ms={p95:F3} source={(manual ? "registered-hotkey" : "injected-message")}");
        if (output != null)
            File.WriteAllText(Path.Combine(output, "stop-suite.json"), JsonSerializer.Serialize(new
            {
                schema = 1, status = p95 <= 250 ? "pass" : "fail", repeats,
                samples = sorted.Length, receipt_to_latch_p95_ms = p95,
                source = manual ? "registered-hotkey" : "injected-message",
                elapsed_ms = clock.Elapsed.TotalMilliseconds,
            }));
        if (p95 > 250) throw new InvalidDataException("Stop latch p95 exceeded 250ms.");
        Console.WriteLine($"PASS {(hosted ? "hosted Windows" : "interactive Windows 11")} emergency-stop repeats={repeats}");
    }
    static void CheckGrantRedemption()
    {
        string nonce = Guid.NewGuid().ToString("N"), incarnation = Guid.NewGuid().ToString("N");
        var grant = new StopGrant(nonce, incarnation, 1, Guid.NewGuid().ToString("N"));
        var request = new SaveRequest("000001", "1250.50", grant.Receipt, grant);
        using var stopped = new EventWaitHandle(false, EventResetMode.ManualReset, EmergencyStop.EventName(nonce));
        using var token = new EventWaitHandle(true, EventResetMode.AutoReset, grant.TokenName(Environment.ProcessId, request));
        using var fence = new WorkerFence(nonce, incarnation);

        void Refuse(SaveRequest candidate)
        {
            try { fence.Accept(candidate); }
            catch (ScopeException ex) when (ex.Code == 6) { return; }
            throw new InvalidDataException("Incorrect grant accepted.");
        }

        Refuse(request with { Amount = "1250.51" });
        fence.Accept(request);
        Refuse(request);
        // Both handles signaled: stop must win even against a still-live token.
        token.Set();
        stopped.Set();
        Refuse(request);
        if (!token.WaitOne(0)) throw new InvalidDataException("Stop consumed the pending grant.");
    }

}

sealed partial class Lab
{
    object? stopEvidence;

    Process LaunchStopWorker(string incarnation)
    {
        long ticks = fixture!.StartTime.ToUniversalTime().Ticks;
        nint hwnd = fixture.MainWindowHandle;
        return StartWorker(["--stop-worker", fixture.Id.ToString(), ticks.ToString(),
            hwnd.ToInt64().ToString(), hosted ? "hosted" : "lab", nonce, incarnation], hwnd);
    }

    public double RunStop(string boundary, bool manual)
    {
        stage = "stop_service_registration";
        using var stop = new EmergencyStop(nonce);
        // A second service must visibly fail to register the same chord. No fallback.
        bool collisionRefused = false;
        try { using var collision = new EmergencyStop(Guid.NewGuid().ToString("N")); }
        catch (InvalidOperationException ex) when (ex.InnerException is Win32Exception { NativeErrorCode: 1409 })
        { collisionRefused = true; }
        if (!collisionRefused) throw new InvalidDataException("Hotkey collision was silently accepted.");

        const string key = "000001";
        LaunchFixture(key);
        item = 1;
        stage = "stop_durable_intent";
        string receipt = Journal(0, "uia-intent", run, store, key, "1250.50");
        if (receipt.Length != 32 || !receipt.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid intent receipt.");
        worker = LaunchStopWorker(stop.Incarnation);
        stop.Own(worker);
        var request = new SaveRequest(key, "1250.50", receipt);
        var grant = stop.Issue(request);
        request = request with { Grant = grant, Journal = run };

        stage = "stop_stale_epoch_refusal";
        ExpectRefusal(LaunchStopWorker(stop.Incarnation), request with { Grant = grant with { Epoch = 0 } }, 6);
        stage = "stop_foreign_incarnation_refusal";
        ExpectRefusal(LaunchStopWorker(Guid.NewGuid().ToString("N")), request, 6);
        stage = "stop_receipt_refusal";
        ExpectRefusal(LaunchStopWorker(stop.Incarnation), request with { Receipt = new string('0', 32) }, 6);

        if (boundary is "before-write" or "after-flush")
        {
            stage = "stop_wait_entered";
            Send(worker, request);
            Wait("entered");
            if (boundary == "after-flush")
            {
                signals["permit-write"].Set();
                stage = "stop_wait_flushed";
                Wait("flushed");
            }
        }

        if (boundary == "blocked-worker")
        {
            stage = "stop_wait_blocked_worker";
            Send(worker, request with { StallBeforeMutation = true });
            Wait("worker-blocked");
        }

        stage = "stop_coordinator_blocked";
        Console.WriteLine($"stop_boundary={boundary} coordinator_waiting=true hotkey={(boundary == "worker-loss" ? "automatic-worker-loss" : "Ctrl+Alt+F10")}");
        // The coordinator performs no stop work while blocked here. In hosted tests
        // another thread posts only a trigger; the registered message loop owns stop.
        bool workerLoss = boundary == "worker-loss";
        if (workerLoss) worker.Kill();
        Task? trigger = manual || workerLoss ? null : Task.Run(stop.InjectMessage);
        stop.WaitStopped(Math.Min(manual ? 20_000 : 6000, Budget().Milliseconds));
        trigger?.GetAwaiter().GetResult();
        stopEvidence = new { source = stop.Source, receipt_to_latch_ms = stop.ReceiptToLatchMs,
            receipt_to_worker_exit_ms = stop.ReceiptToWorkerExitMs, worker_quiescent = stop.WorkerQuiescent };
        string expectedSource = workerLoss ? "worker-exit" : manual ? "registered-hotkey" : "injected-message";
        if (stop.Source != expectedSource) throw new InvalidDataException("Unexpected stop trigger.");
        if (!worker.HasExited || fixture!.HasExited || stop.IsCurrent(grant))
            throw new InvalidDataException("Stop did not fence worker while preserving target.");
        bool admissionRefused = false;
        try { _ = stop.Issue(request with { Receipt = Guid.NewGuid().ToString("N") }); }
        catch (ScopeException ex) when (ex.Code == 6) { admissionRefused = true; }
        if (!admissionRefused) throw new InvalidDataException("Stop re-enabled admission.");
        // Simulate delayed delivery of an already admitted request after stop.
        stage = "stop_queued_grant_refusal";
        ExpectRefusal(LaunchStopWorker(stop.Incarnation), request, 6);

        bool accepted = boundary is "before-write" or "after-flush";
        int expected = accepted ? 1 : 0;
        bool successorAuthorized = ReconcileStopped(accepted, boundary == "after-flush") != null;
        stopEvidence = new
        {
            source = stop.Source, receipt_to_latch_ms = stop.ReceiptToLatchMs,
            receipt_to_worker_exit_ms = stop.ReceiptToWorkerExitMs,
            worker_quiescent = stop.WorkerQuiescent, target_alive_after_stop = true,
            target_quiescent_before_final_recovery = true, stale_grant_refused = true,
            admission_refused = admissionRefused, collision_refused = collisionRefused,
            rows = expected, attention = 1 - expected, successor_authorized = successorAuthorized,
        };
        if (stop.ReceiptToWorkerExitMs > 5500) throw new InvalidDataException("Worker teardown exceeded bound.");
        return stop.ReceiptToLatchMs;
    }

    // Returns the successor receipt when the first grant was provably never
    // redeemed; null when the target accepted the Save.
    string? ReconcileStopped(bool accepted, bool flushed)
    {
        stage = "stop_live_reconciliation";
        string live = Journal(2, "uia-recover", run, store);
        using (var json = JsonDocument.Parse(live))
        {
            if (json.RootElement.GetProperty("attention").GetArrayLength() != 1 ||
                json.RootElement.GetProperty("attention")[0].GetProperty("reason").GetString() != "target_unavailable")
                throw new InvalidDataException("Worker exit incorrectly proved external effect quiescence.");
        }
        // Still no retry: the original target handler may write AFTER worker exit.
        if (accepted)
        {
            if (!flushed)
            {
                signals["permit-write"].Set();
                Wait("flushed", requireWorker: false);
            }
            signals["release"].Set();
            Wait("ack", requireWorker: false);
            acknowledged = 1;
        }
        stage = "stop_target_quiescence";
        if (!fixture!.CloseMainWindow()) throw new IOException("Fixture refused to close.");
        JoinInBudget(fixture);
        if (fixture.ExitCode != 0) throw new IOException("Fixture did not exit cleanly.");
        int expected = accepted ? 1 : 0;
        stage = "stop_fresh_reconciliation";
        for (int pass = 1; pass <= 2; pass++)
        {
            string report = Journal(expected == 0 ? 2 : 0, "uia-recover", run, store);
            File.WriteAllText(Path.Combine(run, $"recovery-{pass}.json"), report);
            using var json = JsonDocument.Parse(report);
            var result = json.RootElement;
            if (result.GetProperty("rows").GetInt32() != expected || result.GetProperty("verified").GetInt32() != expected ||
                result.GetProperty("intents").GetInt32() != 1 || result.GetProperty("duplicates").GetInt32() != 0 ||
                result.GetProperty("unexpected_rows").GetInt32() != 0 || result.GetProperty("attention").GetArrayLength() != 1 - expected ||
                expected == 0 && result.GetProperty("attention")[0].GetProperty("reason").GetString() != "absent")
                throw new InvalidDataException("Stop reconciliation disagrees with authoritative target.");
        }
        // A fresh process cannot obtain a new intent for this operation.
        Journal(1, "uia-intent", run, store, "000001", "1250.50");
        // ADR C: only an unredeemed durable grant, after fresh quiescent absent
        // evidence, authorizes exactly one successor. A redeemed grant never does.
        stage = "stop_successor_authorization";
        string[] retry = ["uia-retry", run, store, "000001", "lab", "stop reconciliation found no effect"];
        if (accepted)
        {
            Journal(3, retry);
            return null;
        }
        string successor = Journal(0, retry);
        if (successor.Length != 32 || !successor.All(Uri.IsHexDigit)) throw new InvalidDataException("Invalid successor receipt.");
        Journal(3, retry);
        return successor;
    }
}
