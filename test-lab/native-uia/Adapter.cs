using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows.Automation;

sealed record SaveRequest(string Employee, string Amount, string Receipt, StopGrant? Grant = null, bool StallBeforeMutation = false);

sealed class ScopeException(int code, string message) : Exception(message)
{
    public int Code { get; } = code;
}

static class Adapter
{
    [DllImport("user32.dll")]
    static extern nint GetForegroundWindow();

    delegate bool WindowVisitor(nint hwnd, nint parameter);
    [DllImport("user32.dll", SetLastError = true)]
    static extern bool EnumWindows(WindowVisitor visitor, nint parameter);
    [DllImport("user32.dll")]
    static extern bool IsWindowVisible(nint hwnd);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(nint hwnd, out uint pid);

    // Runs on the disposable MTA worker's main thread. The supervisor bounds
    // provider calls from another process, including a blocked synchronous Invoke.
    public static void Run(int pid, long startTicks, nint expectedWindow, bool requireForeground, string nonce,
        WorkerFence? fence = null)
    {
        using var target = Process.GetProcessById(pid);
        using var self = Process.GetCurrentProcess();
        string fixture = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "../fixture/LensweftQa.exe"));
        if (target.StartTime.ToUniversalTime().Ticks != startTicks ||
            target.SessionId != self.SessionId ||
            !string.Equals(target.MainModule?.FileName, fixture, StringComparison.OrdinalIgnoreCase))
            throw new ScopeException(3, "Target process identity changed.");

        AutomationElement Window()
        {
            var windows = new List<nint>();
            if (!EnumWindows((handle, _) =>
            {
                GetWindowThreadProcessId(handle, out uint owner);
                if (owner == pid && IsWindowVisible(handle)) windows.Add(handle);
                return true;
            }, 0)) throw new InvalidOperationException("Cannot enumerate fixture windows.");
            if (windows.Count != 1) throw new ScopeException(4, $"Expected one visible fixture window, found {windows.Count}.");
            nint hwnd = windows[0];
            if (hwnd != expectedWindow) throw new ScopeException(5, "Fixture HWND changed.");
            if (target.HasExited || (requireForeground && GetForegroundWindow() != hwnd))
                throw new InvalidOperationException("Fixture window unavailable or focus changed.");
            var root = AutomationElement.FromHandle(hwnd);
            if (root.Current.ProcessId != pid || root.Current.ControlType != ControlType.Window ||
                root.Current.Name != "Lensweft QA — synthetic business app" || !root.Current.IsEnabled)
                throw new InvalidOperationException("Unexpected fixture window or modal dialog.");
            return root;
        }

        var fieldIds = new[] { "employeeId", "amount", "receipt" };
        var fieldSelector = new OrCondition(fieldIds.Select(id =>
            (Condition)new PropertyCondition(AutomationElement.AutomationIdProperty, id)).ToArray());
        Dictionary<string, AutomationElement> ResolveFields(AutomationElement root)
        {
            var result = new Dictionary<string, AutomationElement>(StringComparer.Ordinal);
            foreach (AutomationElement element in root.FindAll(TreeScope.Descendants, fieldSelector))
            {
                if (!result.TryAdd(element.Current.AutomationId, element))
                    throw new InvalidOperationException("Ambiguous fixture field.");
            }
            if (result.Count != fieldIds.Length || !fieldIds.All(result.ContainsKey))
                throw new InvalidOperationException("Unexpected fixture field set.");
            return result;
        }

        void Validate(AutomationElement element, string id, ControlType type)
        {
            var info = element.Current;
            if (info.ProcessId != pid || info.ControlType != type || !info.IsEnabled || info.IsOffscreen || info.IsPassword)
                throw new InvalidOperationException($"{id}: control unavailable.");
        }

        ValuePattern Field(AutomationElement element, string id)
        {
            Validate(element, id, ControlType.Edit);
            return (ValuePattern)element.GetCurrentPattern(ValuePattern.Pattern);
        }

        using var timings = new ChildTimings(nonce);
        int item = 0;
        while (Console.ReadLine() is { } line)
        {
            item++;
            var request = JsonSerializer.Deserialize<SaveRequest>(line) ?? throw new InvalidDataException();
            fence?.Accept(request);
            fence?.StallIfRequested(request);
            var fields = new[] { ("employeeId", request.Employee), ("amount", request.Amount), ("receipt", request.Receipt) };
            long stamp = timings.Start(item, ChildPhase.UiaResolve);
            var resolved = UiaObservation.Read(() => ResolveFields(Window()));
            timings.Finish(item, ChildPhase.UiaResolve, stamp);
            foreach (var (id, value) in fields)
            {
                stamp = timings.Start(item, ChildPhase.UiaResolve);
                var pattern = UiaObservation.Read(() =>
                {
                    var field = Field(resolved[id], id);
                    if (field.Current.IsReadOnly) throw new InvalidOperationException($"{id}: read only.");
                    return field;
                });
                timings.Finish(item, ChildPhase.UiaResolve, stamp);
                stamp = timings.Start(item, ChildPhase.UiaSet);
                fence?.Check();
                pattern.SetValue(value);
                timings.Finish(item, ChildPhase.UiaSet, stamp);
            }

            stamp = timings.Start(item, ChildPhase.UiaResolve);
            resolved = UiaObservation.Read(() => ResolveFields(Window()));
            timings.Finish(item, ChildPhase.UiaResolve, stamp);
            foreach (var (id, value) in fields)
            {
                stamp = timings.Start(item, ChildPhase.UiaResolve);
                var pattern = UiaObservation.Read(() => Field(resolved[id], id));
                timings.Finish(item, ChildPhase.UiaResolve, stamp);
                stamp = timings.Start(item, ChildPhase.UiaRead);
                if (UiaObservation.Read(() => pattern.Current.Value) != value)
                    throw new InvalidOperationException($"{id}: value changed before Save.");
                timings.Finish(item, ChildPhase.UiaRead, stamp);
            }
            stamp = timings.Start(item, ChildPhase.UiaResolve);
            var invoke = UiaObservation.Read(() =>
            {
                var buttons = Window().FindAll(TreeScope.Descendants,
                    new PropertyCondition(AutomationElement.AutomationIdProperty, "saveButton"));
                if (buttons.Count != 1) throw new InvalidOperationException("Expected one Save control.");
                var save = buttons[0];
                Validate(save, "saveButton", ControlType.Button);
                return (InvokePattern)save.GetCurrentPattern(InvokePattern.Pattern);
            });
            timings.Finish(item, ChildPhase.UiaResolve, stamp);
            stamp = timings.Start(item, ChildPhase.UiaInvoke);
            fence?.Check();
            invoke.Invoke();
            timings.Finish(item, ChildPhase.UiaInvoke, stamp);
            // Returning from Invoke is not a business acknowledgement.
        }
    }
}
