using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows.Automation;

sealed record SaveRequest(string Employee, string Amount, string Receipt);

static class Adapter
{
    [DllImport("user32.dll")]
    static extern nint GetForegroundWindow();

    // Runs on the disposable MTA worker's main thread. The supervisor bounds
    // provider calls from another process, including a blocked synchronous Invoke.
    public static void Run(int pid, long startTicks, bool requireForeground)
    {
        using var target = Process.GetProcessById(pid);
        using var self = Process.GetCurrentProcess();
        string fixture = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "../fixture/LensweftQa.exe"));
        if (target.StartTime.ToUniversalTime().Ticks != startTicks ||
            target.SessionId != self.SessionId ||
            !string.Equals(target.MainModule?.FileName, fixture, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException("Target process identity changed.");

        AutomationElement Window()
        {
            target.Refresh();
            nint hwnd = target.MainWindowHandle;
            if (target.HasExited || hwnd == 0 || (requireForeground && GetForegroundWindow() != hwnd))
                throw new InvalidOperationException("Fixture window unavailable or focus changed.");
            var root = AutomationElement.FromHandle(hwnd);
            if (root.Current.ProcessId != pid || root.Current.ControlType != ControlType.Window ||
                root.Current.Name != "Lensweft QA — synthetic business app" || !root.Current.IsEnabled)
                throw new InvalidOperationException("Unexpected fixture window or modal dialog.");
            return root;
        }

        AutomationElement Control(AutomationElement root, string id, ControlType type)
        {
            var matches = root.FindAll(TreeScope.Descendants, new PropertyCondition(AutomationElement.AutomationIdProperty, id));
            if (matches.Count != 1)
                throw new InvalidOperationException($"{id}: expected one control, found {matches.Count}.");
            var element = matches[0];
            var info = element.Current;
            if (info.ProcessId != pid || info.ControlType != type || !info.IsEnabled || info.IsOffscreen || info.IsPassword)
                throw new InvalidOperationException($"{id}: control unavailable.");
            return element;
        }

        while (Console.ReadLine() is { } line)
        {
            var request = JsonSerializer.Deserialize<SaveRequest>(line) ?? throw new InvalidDataException();
            var fields = new[] { ("employeeId", request.Employee), ("amount", request.Amount), ("receipt", request.Receipt) };
            var root = Window();
            foreach (var (id, value) in fields)
            {
                var element = Control(root, id, ControlType.Edit);
                var pattern = (ValuePattern)element.GetCurrentPattern(ValuePattern.Pattern);
                if (pattern.Current.IsReadOnly) throw new InvalidOperationException($"{id}: read only.");
                pattern.SetValue(value);
            }

            root = Window();
            foreach (var (id, value) in fields)
            {
                var element = Control(root, id, ControlType.Edit);
                if (((ValuePattern)element.GetCurrentPattern(ValuePattern.Pattern)).Current.Value != value)
                    throw new InvalidOperationException($"{id}: value changed before Save.");
            }
            var save = Control(Window(), "saveButton", ControlType.Button);
            ((InvokePattern)save.GetCurrentPattern(InvokePattern.Pattern)).Invoke();
            // Returning from Invoke is not a business acknowledgement.
        }
    }
}
