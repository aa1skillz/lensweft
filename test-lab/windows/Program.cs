using System.Drawing;
using System.Windows.Forms;
using System.Text.Json;

// Test-only fixture. No network, no real business data, no privileged operations.
static class Program
{
    [STAThread]
    static int Main(string[] args)
    {
        try
        {
            if (args.Length == 0)
            {
                using var defaultStore = new RecordStore(Path.Combine(Path.GetTempPath(), "LensweftQaSynthetic", "default"));
                RunDesktop(defaultStore);
                return 0;
            }

            if (args is not ["--store", var directory, .. var operation] || !Path.IsPathFullyQualified(directory))
                return Usage();

            switch (operation)
            {
                case []:
                    using (var store = new RecordStore(directory))
                        RunDesktop(store);
                    break;
                case ["--uia-lab", var nonce, var faultEmployee, .. var uiOptions]
                    when uiOptions is [] or ["--ambiguous-window"] or ["--arm-one-item"] ||
                        uiOptions is ["--arm-one-item", "--arm-fault", "no-foreground" or "other-process"] ||
                        uiOptions is ["--diagnostic-fault", "root-name" or "field-ambiguous" or "field-missing" or "disabled" or "password" or "read-only" or "save-missing" or "save-ambiguous" or "window-secondary" or "window-recreate"]:
                    using (var gate = new RecoveryGate(nonce, faultEmployee))
                    using (var store = new RecordStore(directory))
                    {
                        store.PrepareLabLog();
                        RunDesktop(store, gate, uiOptions is ["--ambiguous-window"],
                            uiOptions is ["--diagnostic-fault", var fault] ? fault : null,
                            uiOptions is ["--arm-one-item", ..], uiOptions is ["--arm-one-item", "--arm-fault", var armFault] ? armFault : null);
                    }
                    break;
                case ["--query-record", var id]:
                    using (var store = new RecordStore(directory))
                    {
                        var amounts = store.Query(id);
                        Console.WriteLine(JsonSerializer.Serialize(new { Count = amounts.Count, Amounts = amounts }));
                    }
                    break;
                case ["--save-record", var id, var amount, .. var options]
                    when options is [] or ["--crash-after-save"]:
                    using (var store = new RecordStore(directory))
                        store.Save(id, amount, crashAfterSave: options.Length == 1);
                    break;
                default:
                    return Usage();
            }
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Fixture error: {ex.GetType().Name}");
            return 1;
        }
    }

    static void RunDesktop(RecordStore store, RecoveryGate? gate = null, bool ambiguous = false, string? diagnosticFault = null,
        bool arm = false, string? armFault = null)
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        using var form = new QaForm(store, gate, ambiguous, diagnosticFault, arm, armFault);
        Application.Run(form);
    }

    static int Usage()
    {
        Console.Error.WriteLine("Usage: LensweftQa [--store <absolute directory> [--query-record <id> | --save-record <id> <amount> [--crash-after-save]]]");
        return 2;
    }
}

sealed class QaForm : Form {
    readonly TextBox employee = new() { Name="employeeId", AccessibleName="Employee ID", Width=245 };
    readonly TextBox amount = new() { Name="amount", AccessibleName="Amount", Width=245 };
    readonly TextBox secret = new() { Name="password", AccessibleName="Password fixture", UseSystemPasswordChar=true, Width=245 };
    readonly Label status = new() { Name="statusText", AccessibleName="Save status", AutoSize=true, Text="Ready" };
    readonly RecordStore store;
    readonly CheckBox crash = new() { Name="crashAfterSave", AccessibleName="Crash after durable save", Text="Crash after durable save", AutoSize=true };
    readonly LegacyPanel legacy = new() { Width=540, Height=130 };
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern nint GetForegroundWindow();
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern nint GetDesktopWindow();
    public QaForm(RecordStore store, RecoveryGate? gate, bool ambiguous, string? diagnosticFault, bool arm = false, string? armFault = null){
        var receipt = new TextBox { Name="receipt", AccessibleName="Operation receipt", Width=280 };
        if (gate != null)
        {
            Activated += (_, _) => gate.Timings.RecordFixtureEvent(FixtureEvent.Activated);
            Deactivate += (_, _) => gate.Timings.RecordFixtureEvent(FixtureEvent.Deactivated);
            HandleCreated += (_, _) => gate.Timings.RecordFixtureEvent(FixtureEvent.HandleCreated);
            HandleDestroyed += (_, _) => gate.Timings.RecordFixtureEvent(FixtureEvent.HandleDestroyed);
        }
        Shown += (_, _) =>
        {
            if (ambiguous)
            {
                var second = new Form { Text = Text };
                second.Show(this);
            }
            gate?.Ready();
        };
        this.store=store;
        Text="Lensweft QA — synthetic business app"; Width=680; Height=630; Font=new Font("Segoe UI",10); StartPosition=FormStartPosition.CenterScreen;
        var stack=new FlowLayoutPanel { Dock=DockStyle.Fill, FlowDirection=FlowDirection.TopDown, WrapContents=false, AutoScroll=true, Padding=new Padding(20) };
        Controls.Add(stack);
        stack.Controls.Add(new Label {Text="Synthetic business entry",AutoSize=true,Font=new Font(Font.FontFamily,14,FontStyle.Bold)});
        stack.Controls.Add(new Label{Text="Employee ID (leading zeros are intentional)",AutoSize=true});stack.Controls.Add(employee);
        stack.Controls.Add(new Label{Text="Amount",AutoSize=true});stack.Controls.Add(amount);
        if (gate != null)
        {
            stack.Controls.Add(new Label { Text="Operation receipt", AutoSize=true });
            stack.Controls.Add(receipt);
        }
        stack.Controls.Add(new Label{Text="Password fixture — recorder must ignore",AutoSize=true});stack.Controls.Add(secret);
        var save=new Button {Name="saveButton",AccessibleName="Save record",Text="Save record",AutoSize=true};save.Click+=(_,_)=>{
            if(string.IsNullOrWhiteSpace(employee.Text)){status.Text="Missing employee ID";return;}
            try {
                int item = gate?.BeginSave() ?? 0;
                var timings = gate?.Timings;
                long stamp = timings?.Start(item, ChildPhase.FixtureBeforeWrite) ?? 0;
                gate?.BeforeWrite(employee.Text);
                timings?.Finish(item, ChildPhase.FixtureBeforeWrite, stamp);
                int count = store.Save(employee.Text, amount.Text, crash.Checked, gate == null ? null : receipt.Text,
                    timings, item);
                stamp = timings?.Start(item, ChildPhase.FixtureBeforeAck) ?? 0;
                gate?.AfterFlush(employee.Text);
                timings?.Finish(item, ChildPhase.FixtureBeforeAck, stamp);
                stamp = timings?.Start(item, ChildPhase.FixtureAck) ?? 0;
                status.Text=$"Saved {employee.Text}; count={count}";
                gate?.Acknowledge();
                timings?.Finish(item, ChildPhase.FixtureAck, stamp);
            } catch(Exception ex){status.Text=$"Fixture save error: {ex.GetType().Name}";}
            status.AccessibleName="Save status";
        };
        if (gate?.Timings.Controls is { Enabled: true } trace)
        {
            ControlObserver.Attach(trace, this, FixturePart.Main);
            ControlObserver.Attach(trace, employee, FixturePart.Employee);
            ControlObserver.Attach(trace, amount, FixturePart.Amount);
            ControlObserver.Attach(trace, receipt, FixturePart.Receipt);
            ControlObserver.Attach(trace, save, FixturePart.Save);
        }
        stack.Controls.Add(save);stack.Controls.Add(crash);
        var query=new Button{Name="queryButton",AccessibleName="Query saved record",Text="Query saved record",AutoSize=true};query.Click+=(_,_)=>{
            try
            {
                var amounts = store.Query(employee.Text);
                status.Text = amounts.Count == 1
                    ? $"Found {employee.Text}; count=1; amount={JsonSerializer.Serialize(amounts[0])}"
                    : $"Found {employee.Text}; count={amounts.Count}";
            }
            catch (Exception ex) { status.Text = $"Fixture query error: {ex.GetType().Name}"; }
        };stack.Controls.Add(query);stack.Controls.Add(status);
        if (arm && gate != null)
        {
            // Opt-in one-item lab control. Disabled until the supervisor signals that hooks and
            // the exact worker binding exist; one click only; no focus API is ever called.
            var armButton = new Button { Name = "armOneItem", AccessibleName = "Arm one item", Text = "Arm one item", AutoSize = true, Enabled = false };
            armButton.Click += (_, _) =>
            {
                armButton.Enabled = false;
                // The sample is taken here, once. Fault values are hosted control injections only.
                nint foreground = armFault switch { "no-foreground" => 0, "other-process" => GetDesktopWindow(), _ => GetForegroundWindow() };
                if (gate.Timings.RecordArmClick(foreground)) gate.Armed.Set();
            };
            ThreadPool.RegisterWaitForSingleObject(gate.ArmEnable, (_, _) => BeginInvoke((Action)(() =>
            {
                armButton.Enabled = true;
                gate.Timings.RecordArmEnabled();
                gate.ArmAck.Set();
            })), null, Timeout.Infinite, true);
            // Hosted controls only: a supervisor-injected click. A disabled button is not clicked.
            ThreadPool.RegisterWaitForSingleObject(gate.ArmInject, (_, _) => BeginInvoke((Action)(() =>
            {
                if (armButton.Enabled) armButton.PerformClick();
                else { gate.Timings.RecordArmDisabledInjection(); gate.ArmAck.Set(); }
            })), null, Timeout.Infinite, false);
            stack.Controls.Add(armButton);
        }
        var duplicate=new FlowLayoutPanel{Width=540,Height=40};for(int i=0;i<2;i++)duplicate.Controls.Add(new Button{Text="Duplicate",AccessibleName="Duplicate",AutoSize=true});stack.Controls.Add(duplicate);
        var modal=new Button{Text="Open modal",AutoSize=true};modal.Click+=(_,_)=>MessageBox.Show(this,"Synthetic confirmation","QA dialog",MessageBoxButtons.OKCancel);stack.Controls.Add(modal);
        var flags=new FlowLayoutPanel{Width=540,Height=36};var dark=new CheckBox{Text="Dark legacy theme",AutoSize=true};var two=new CheckBox{Text="Two identical targets",AutoSize=true};dark.CheckedChanged+=(_,_)=>{legacy.Dark=dark.Checked;legacy.Invalidate();};two.CheckedChanged+=(_,_)=>{legacy.Duplicate=two.Checked;legacy.Invalidate();};flags.Controls.Add(dark);flags.Controls.Add(two);stack.Controls.Add(flags);stack.Controls.Add(legacy);
        legacy.Clicked+=()=>status.Text="Legacy clicked";
        // Explicit synthetic regression faults; ordinary lab behavior is unchanged.
        switch (diagnosticFault)
        {
            case "root-name": Text = "Synthetic unexpected root"; break;
            case "field-ambiguous": stack.Controls.Add(new TextBox { Name = "employeeId" }); break;
            case "field-missing": employee.Name = "missingEmployee"; break;
            case "disabled": employee.Enabled = false; break;
            case "password": employee.UseSystemPasswordChar = true; break;
            case "read-only": employee.ReadOnly = true; break;
            case "save-missing": save.Name = "missingSave"; break;
            case "save-ambiguous": stack.Controls.Add(new Button { Name = "saveButton" }); break;
            // Window-event controls: injected, deterministic fixture behavior used to
            // prove event signatures. They are not a reproduction of the native cause.
            case "window-secondary":
                // Shown synchronously while the receipt SetValue is being applied, so it
                // exists before the worker's next window enumeration. Main handle untouched.
                Form? secondary = null;
                receipt.TextChanged += (_, _) =>
                {
                    if (secondary != null || receipt.Text.Length == 0) return;
                    secondary = new Form { Text = Text };
                    secondary.Show(this);
                };
                break;
            case "window-recreate":
                // Supervisor-triggered, before any dispatch: recreate the main handle
                // once and acknowledge only after the recreation has completed.
                var control = gate!.Control;
                var done = gate.ControlDone;
                ThreadPool.RegisterWaitForSingleObject(control, (_, _) => BeginInvoke((Action)(() =>
                {
                    RecreateHandle();
                    done.Set();
                })), null, Timeout.Infinite, true);
                break;
        }
    }
}
sealed class LegacyPanel : Control {
    public bool Dark, Duplicate; public event Action? Clicked;
    Rectangle Target(int i)=>new(24+210*i,45,152,38);
    protected override void OnPaint(PaintEventArgs e){base.OnPaint(e); e.Graphics.Clear(Dark?Color.FromArgb(27,29,33):Color.FromArgb(244,245,247)); e.Graphics.DrawString("Custom painted control — image matching fixture",Font,Dark?Brushes.White:Brushes.Black,12,10);for(int i=0;i<(Duplicate?2:1);i++){e.Graphics.FillRectangle(Brushes.RoyalBlue,Target(i));TextRenderer.DrawText(e.Graphics,"Confirm legacy",Font,Target(i),Color.White,TextFormatFlags.HorizontalCenter|TextFormatFlags.VerticalCenter);}}
    protected override void OnMouseDown(MouseEventArgs e){base.OnMouseDown(e); if(Target(0).Contains(e.Location)||(Duplicate&&Target(1).Contains(e.Location)))Clicked?.Invoke();}
}
