using System.Globalization;

// Command-line plan, scenario sequencing and exit-code mapping, shared by Main and the
// regressions so the tests exercise the code the CLI actually runs.
sealed record CliPlan(bool Hosted, string? Output, bool Varied, bool Emergency, bool ManualHotkey, bool ArmOneItem,
    bool DefaultOneItem, int Repeats, string[] Inputs, int Count);

static class Cli
{
    const string EvidenceOption = "--evidence-dir=";
    const string RepeatOption = "--stop-repeat=";

    public static CliPlan Parse(string[] args)
    {
        bool hosted = args.Contains("--hosted");
        string? output = args.SingleOrDefault(a => a.StartsWith(EvidenceOption, StringComparison.Ordinal))?[EvidenceOption.Length..];
        bool varied = args.Contains("--varied-amounts");
        bool emergency = args.Contains("--emergency-stop");
        bool manualHotkey = args.Contains("--manual-hotkey");
        bool armOneItem = args.Contains("--arm-one-item");
        bool defaultOneItem = args.Contains("--default-one-item");
        if (armOneItem && emergency)
            throw new ArgumentException("Arm and emergency-stop scenarios cannot be combined.");
        int repeats = int.Parse(args.SingleOrDefault(a => a.StartsWith(RepeatOption, StringComparison.Ordinal))?[RepeatOption.Length..] ?? "1",
            CultureInfo.InvariantCulture);
        if (repeats is < 1 or > 100 || manualHotkey && (hosted || !emergency || repeats != 1) || !emergency && repeats != 1)
            throw new ArgumentException("Invalid emergency stop options.");
        var inputs = args.Where(a => a is not ("--hosted" or "--varied-amounts" or "--arm-one-item" or "--default-one-item") &&
            a is not ("--emergency-stop" or "--manual-hotkey") &&
            !a.StartsWith(RepeatOption, StringComparison.Ordinal) && !a.StartsWith(EvidenceOption, StringComparison.Ordinal)).ToArray();
        int count = inputs.Length == 0 ? (varied ? 3 : 1) : int.Parse(inputs.Single(), CultureInfo.InvariantCulture);
        if (varied ? inputs.Length != 0 : count is not (1 or 100 or 1000))
            throw new ArgumentException("Use 1, 100, 1000 or --varied-amounts.");
        // Opt-in one-scenario mode: interactive default admission path, exactly one item, nothing else.
        if (defaultOneItem && (hosted || armOneItem || varied || emergency || manualHotkey || repeats != 1 || inputs.Length != 0 || count != 1))
            throw new ArgumentException("--default-one-item is interactive, exactly one item and cannot be combined with other modes.");
        return new(hosted, output, varied, emergency, manualHotkey, armOneItem, defaultOneItem, repeats, inputs, count);
    }

    // The existing sequence for a plain run: the selected scenario, then (count 1 only) the
    // late-write and ambiguous-window follow-ons. --default-one-item ends after the first
    // scenario whatever its outcome; a failing scenario throws before any follow-on.
    // `create` and `primary` are regression seams only.
    public static void RunScenarios(CliPlan plan, Func<bool, int, string?, Lab>? create = null, Func<Action, Action>? primary = null)
    {
        create ??= (hosted, count, output) => new Lab(hosted, count, output);
        var lab = create(plan.Hosted, plan.Count, plan.Output);
        Action first = () => lab.Run(variedAmounts: plan.Varied);
        lab.Execute(plan.Varied ? "varied-amounts" : "after-flush", primary == null ? first : primary(first));
        if (plan.DefaultOneItem || plan.Count != 1) return;
        var late = create(plan.Hosted, 1, plan.Output);
        late.Execute("late-write", () => late.Run(lateWrite: true));
        var ambiguous = create(plan.Hosted, 1, plan.Output);
        ambiguous.Execute("ambiguous-window", ambiguous.RejectAmbiguous);
    }

    // Exit codes are unchanged: scope refusals keep their code, INCONCLUSIVE (no intent,
    // SetValue or dispatch) is 7, everything else is a FAIL (1).
    public static int Handle(Exception ex)
    {
        switch (ex)
        {
            case ScopeException scope:
                Console.Error.WriteLine($"Scope refused: {scope.Message}");
                return scope.Code;
            case ForegroundNotReady notReady:
                // No retry, wait or focus change.
                Console.Error.WriteLine($"INCONCLUSIVE foreground_admission=not_ready relation={notReady.Relation}");
                return 7;
            case ArmInconclusive arm:
                Console.Error.WriteLine($"INCONCLUSIVE arm_reason={arm.Reason}");
                return 7;
            default:
                // The hosted transcript is public. Roslyn/Win32/SQLite exception text can contain paths.
                Console.Error.WriteLine(ex is DeadlineExpired deadline
                    ? $"FAIL deadline={deadline.Budget}" : $"FAIL {ex.GetType().Name} hresult=0x{ex.HResult:X8}");
                return 1;
        }
    }
}
