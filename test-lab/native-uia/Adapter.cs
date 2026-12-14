using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows.Automation;

// Journal is the coordinator's journal directory. The worker redeems the durable
// grant there before the first SetValue and refuses every request without it.
sealed record SaveRequest(string Employee, string Amount, string Receipt, StopGrant? Grant = null, bool StallBeforeMutation = false,
    string? Journal = null);

sealed class ScopeException(int code, string message) : Exception(message)
{
    public int Code { get; } = code;
}

static class Adapter
{
    static UiaControl Control(string id) => id switch
    {
        "employeeId" => UiaControl.EmployeeId, "amount" => UiaControl.Amount,
        "receipt" => UiaControl.Receipt, "saveButton" => UiaControl.SaveButton,
        _ => UiaControl.None,
    };

    delegate bool WindowVisitor(nint hwnd, nint parameter);
    [DllImport("user32.dll", SetLastError = true)]
    static extern bool EnumWindows(WindowVisitor visitor, nint parameter);
    [DllImport("user32.dll")]
    static extern bool IsWindowVisible(nint hwnd);

    // Runs on the disposable MTA worker's main thread. The supervisor bounds
    // provider calls from another process, including a blocked synchronous Invoke.
    public static void Run(int pid, long startTicks, nint expectedWindow, bool requireForeground, string nonce, string diagnosticToken,
        WorkerFence fence)
    {
        using var diagnostic = new WorkerDiagnostic(diagnosticToken);
        var context = new DiagnosticContext();
        try { RunCore(pid, startTicks, expectedWindow, requireForeground, nonce, context, fence); }
        catch (Exception ex)
        {
            // Preserve the original failure/exit code even if diagnostic publication fails.
            try { diagnostic.Write(context.Capture(ex)); }
            catch { Console.Error.WriteLine("worker_diagnostic=unavailable"); }
            throw;
        }
    }

    static void RunCore(int pid, long startTicks, nint expectedWindow, bool requireForeground, string nonce,
        DiagnosticContext context, WorkerFence fence)
    {
        context.At(UiaReason.ProcessLookup);
        using var target = Process.GetProcessById(pid);
        using var self = Process.GetCurrentProcess();
        string fixture = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "../fixture/LensweftQa.exe"));
        context.At(UiaReason.ProcessIdentityRead);
        context.Require(target.StartTime.ToUniversalTime().Ticks == startTicks, UiaReason.ProcessStartMismatch, 3);
        context.Require(target.SessionId == self.SessionId, UiaReason.ProcessSessionMismatch, 3);
        context.Require(string.Equals(target.MainModule?.FileName, fixture, StringComparison.OrdinalIgnoreCase),
            UiaReason.ProcessImageMismatch, 3);

        using var timings = new ChildTimings(nonce);
        var foreground = ForegroundGuard.Native(timings.ElapsedUs);
        var trace = timings.Controls.Enabled ? timings.Controls : null;

        AutomationElement Window(ResolvePoint point)
        {
            context.At(UiaReason.WindowEnumeration, UiaControl.Root);
            var windows = new List<nint>();
            if (!EnumWindows((handle, _) =>
            {
                ForegroundGuard.GetWindowThreadProcessId(handle, out uint owner);
                if (owner == pid && IsWindowVisible(handle)) windows.Add(handle);
                return true;
            }, 0)) throw new InvalidOperationException("Cannot enumerate fixture windows.");
            context.Require(windows.Count != 0, UiaReason.WindowMissing, 4);
            context.Require(windows.Count == 1, UiaReason.WindowAmbiguous, 4);
            nint hwnd = windows[0];
            context.Require(hwnd == expectedWindow, UiaReason.WindowHandleMismatch, 5);
            context.At(UiaReason.TargetState, UiaControl.Root);
            context.Require(!target.HasExited, UiaReason.TargetExited);
            if (requireForeground)
            {
                context.At(UiaReason.ForegroundRead, UiaControl.Root);
                foreground.Check(hwnd, (uint)pid, point, context, trace);
            }
            context.At(UiaReason.RootFromHandle, UiaControl.Root);
            var root = AutomationElement.FromHandle(hwnd);
            context.At(UiaReason.RootProperties, UiaControl.Root);
            context.Require(root.Current.ProcessId == pid, UiaReason.RootProcessMismatch);
            context.Require(root.Current.ControlType == ControlType.Window, UiaReason.RootTypeMismatch);
            context.Require(root.Current.Name == "Lensweft QA — synthetic business app", UiaReason.RootNameMismatch);
            context.Require(root.Current.IsEnabled, UiaReason.RootDisabled);
            return root;
        }

        var fieldIds = new[] { "employeeId", "amount", "receipt" };
        var fieldSelector = new OrCondition(fieldIds.Select(id =>
            (Condition)new PropertyCondition(AutomationElement.AutomationIdProperty, id)).ToArray());
        Dictionary<string, AutomationElement> ResolveFields(AutomationElement root)
        {
            context.At(UiaReason.FieldSearch, UiaControl.Root);
            var result = new Dictionary<string, AutomationElement>(StringComparer.Ordinal);
            foreach (AutomationElement element in root.FindAll(TreeScope.Descendants, fieldSelector))
            {
                context.At(UiaReason.FieldProperties);
                string id = element.Current.AutomationId;
                context.At(UiaReason.FieldProperties, Control(id));
                context.Require(result.TryAdd(id, element), UiaReason.FieldAmbiguous);
            }
            context.Require(result.Count == fieldIds.Length && fieldIds.All(result.ContainsKey), UiaReason.FieldSetMismatch);
            return result;
        }

        void Validate(AutomationElement element, string id, ControlType type)
        {
            context.At(UiaReason.ControlProperties, Control(id));
            var info = element.Current;
            context.Require(info.ProcessId == pid, UiaReason.ControlProcessMismatch);
            context.Require(info.ControlType == type, UiaReason.ControlTypeMismatch);
            context.Require(info.IsEnabled, UiaReason.ControlDisabled);
            context.Require(!info.IsOffscreen, UiaReason.ControlOffscreen);
            context.Require(!info.IsPassword, UiaReason.ControlPassword);
        }

        ValuePattern Field(AutomationElement element, string id)
        {
            Validate(element, id, ControlType.Edit);
            context.At(UiaReason.ValuePatternResolution, Control(id));
            return (ValuePattern)element.GetCurrentPattern(ValuePattern.Pattern);
        }

        int item = 0;
        long Start(ChildPhase phase)
        {
            context.Phase = phase switch
            {
                ChildPhase.UiaResolve => WorkerPhase.UiaResolve,
                ChildPhase.UiaSet => WorkerPhase.UiaSet,
                ChildPhase.UiaRead => WorkerPhase.UiaRead,
                ChildPhase.UiaInvoke => WorkerPhase.UiaInvoke,
                _ => throw new InvalidOperationException(),
            };
            return timings.Start(item, phase);
        }
        while (true)
        {
            context.Phase = WorkerPhase.Request;
            context.Ordinal = Math.Min(item + 1, 1000);
            context.At(UiaReason.RequestRead);
            if (Console.ReadLine() is not { } line) break;
            item++;
            context.At(UiaReason.RequestDecode);
            var request = JsonSerializer.Deserialize<SaveRequest>(line) ?? throw new InvalidDataException();
            context.At(UiaReason.FenceAccept);
            fence.Check();
            var fields = new[] { ("employeeId", request.Employee), ("amount", request.Amount), ("receipt", request.Receipt) };
            long stamp = Start(ChildPhase.UiaResolve);
            var resolved = UiaObservation.Read(() => ResolveFields(Window(ResolvePoint.BeforeSet)));
            timings.Finish(item, ChildPhase.UiaResolve, stamp);
            context.At(UiaReason.FenceAccept);
            fence.Accept(request);
            context.At(UiaReason.FenceStall);
            fence.StallIfRequested(request);
            bool redeemed = false;
            foreach (var (id, value) in fields)
            {
                stamp = Start(ChildPhase.UiaResolve);
                var pattern = UiaObservation.Read(() =>
                {
                    var field = Field(resolved[id], id);
                    context.At(UiaReason.ValuePatternProperties, Control(id));
                    context.Require(!field.Current.IsReadOnly, UiaReason.FieldReadOnly);
                    return field;
                });
                timings.Finish(item, ChildPhase.UiaResolve, stamp);
                stamp = Start(ChildPhase.UiaSet);
                if (!redeemed)
                {
                    // The last durable step before the first mutation of this attempt.
                    // Until it commits, a successor may still be authorized; after it,
                    // never. A stop that is already latched must not spend the grant.
                    context.At(UiaReason.FenceCheck, Control(id));
                    fence.Check();
                    context.At(UiaReason.GrantRedeem, Control(id));
                    DurableGrant.Redeem(request);
                    redeemed = true;
                }
                context.At(UiaReason.FenceCheck, Control(id));
                fence.Check();
                context.At(UiaReason.SetValue, Control(id));
                int mark = timings.BeginSetValue(item, id switch
                { "employeeId" => SetValueField.EmployeeId, "amount" => SetValueField.Amount, _ => SetValueField.Receipt });
                pattern.SetValue(value);
                timings.EndSetValue(mark);
                timings.Finish(item, ChildPhase.UiaSet, stamp);
            }

            stamp = Start(ChildPhase.UiaResolve);
            trace?.Readback(item, returned: false);
            resolved = UiaObservation.Read(() => ResolveFields(Window(ResolvePoint.BeforeReadback)),
                trace == null ? null : attempt => trace.Retry(item, attempt));
            trace?.Readback(item, returned: true);
            timings.Finish(item, ChildPhase.UiaResolve, stamp);
            foreach (var (id, value) in fields)
            {
                stamp = Start(ChildPhase.UiaResolve);
                var pattern = UiaObservation.Read(() => Field(resolved[id], id));
                timings.Finish(item, ChildPhase.UiaResolve, stamp);
                stamp = Start(ChildPhase.UiaRead);
                context.At(UiaReason.ValueRead, Control(id));
                context.Require(UiaObservation.Read(() => pattern.Current.Value) == value, UiaReason.ValueMismatch);
                timings.Finish(item, ChildPhase.UiaRead, stamp);
            }
            stamp = Start(ChildPhase.UiaResolve);
            var invoke = UiaObservation.Read(() =>
            {
                var root = Window(ResolvePoint.BeforeSave);
                context.At(UiaReason.SaveSearch, UiaControl.SaveButton);
                var buttons = root.FindAll(TreeScope.Descendants,
                    new PropertyCondition(AutomationElement.AutomationIdProperty, "saveButton"));
                context.Require(buttons.Count != 0, UiaReason.SaveMissing);
                context.Require(buttons.Count == 1, UiaReason.SaveAmbiguous);
                var save = buttons[0];
                Validate(save, "saveButton", ControlType.Button);
                context.At(UiaReason.InvokePatternResolution, UiaControl.SaveButton);
                return (InvokePattern)save.GetCurrentPattern(InvokePattern.Pattern);
            });
            timings.Finish(item, ChildPhase.UiaResolve, stamp);
            stamp = Start(ChildPhase.UiaInvoke);
            context.At(UiaReason.FenceCheck, UiaControl.SaveButton);
            fence.Check();
            context.At(UiaReason.Invoke, UiaControl.SaveButton);
            invoke.Invoke();
            timings.Finish(item, ChildPhase.UiaInvoke, stamp);
            // Returning from Invoke is not a business acknowledgement.
        }
    }
}
