static class ControlObserver
{
    public static void Attach(ControlTrace trace, Control control, FixturePart part)
    {
        int generation = 0;
        nint handle = 0;
        void Mark(ControlChange change) => trace.Mark(part, change, generation, handle);
        void Created()
        {
            if (!control.IsHandleCreated) return;
            handle = control.Handle;
            generation++;
            Mark(ControlChange.Created);
        }
        control.HandleCreated += (_, _) => Created();
        control.HandleDestroyed += (_, _) =>
        {
            Mark(ControlChange.Destroyed);
            handle = 0;
        };
        control.GotFocus += (_, _) => Mark(ControlChange.GotFocus);
        control.LostFocus += (_, _) => Mark(ControlChange.LostFocus);
        if (control is TextBox) control.TextChanged += (_, _) => Mark(ControlChange.TextChanged);
        if (control.IsHandleCreated) Created();
    }
}
