// Operador de janelas do Windows (user32), compilado pelo PowerShell com
// Add-Type a cada chamada. Sem dependências além do .NET Framework.
//
// Janelas são identificadas pelo HWND em hexadecimal ("0x1A2B"), o mesmo
// formato do `wmctrl` no Linux.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class UltronWin
{
    delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);

    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int max);
    [DllImport("user32.dll")] static extern int GetWindowTextLengthW(IntPtr h);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr h, int index);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attr, out int value, int size);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] static extern bool BringWindowToTop(IntPtr h);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern bool AttachThreadInput(uint from, uint to, bool attach);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern uint SendInput(uint count, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("advapi32.dll")] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll")] static extern bool GetTokenInformation(IntPtr token, int cls, out int info, int size, out int returned);

    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
    [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx; public int dy; public uint data; public uint flags; public uint time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort vk; public ushort scan; public uint flags; public uint time; public IntPtr extra; }
    [StructLayout(LayoutKind.Explicit)] struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTUNION u; }

    const uint KEYEVENTF_KEYUP = 0x2, KEYEVENTF_UNICODE = 0x4;
    const uint MOUSEEVENTF_LEFTDOWN = 0x2, MOUSEEVENTF_LEFTUP = 0x4;

    /// Coordenadas em pixels físicos (sem a virtualização de DPI).
    public static void Init() { SetProcessDPIAware(); }

    public static IntPtr Parse(string id)
    {
        string hex = id.Trim();
        if (hex.StartsWith("0x", StringComparison.OrdinalIgnoreCase)) hex = hex.Substring(2);
        return new IntPtr(Convert.ToInt64(hex, 16));
    }

    /// Janelas de nível superior visíveis com título, uma por linha:
    /// `0xHWND<TAB>pid<TAB>processo<TAB>título`. Inclui diálogos e segundas
    /// janelas; ignora janelas de ferramenta e as "escondidas" pelo DWM
    /// (apps da Store suspensos).
    public static string List()
    {
        var sb = new StringBuilder();
        EnumProc cb = delegate (IntPtr h, IntPtr l)
        {
            if (!IsWindowVisible(h)) return true;
            int len = GetWindowTextLengthW(h);
            if (len == 0) return true;
            if ((GetWindowLongW(h, -20) & 0x80) != 0) return true; // WS_EX_TOOLWINDOW
            int cloaked;
            if (DwmGetWindowAttribute(h, 14, out cloaked, 4) == 0 && cloaked != 0) return true;
            var title = new StringBuilder(len + 1);
            GetWindowTextW(h, title, title.Capacity);
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            string name = "";
            try { name = Process.GetProcessById((int)pid).ProcessName; } catch { }
            sb.Append("0x").Append(h.ToInt64().ToString("X")).Append('\t')
              .Append(pid).Append('\t').Append(name).Append('\t')
              .Append(Clean(title.ToString())).Append('\n');
            return true;
        };
        EnumWindows(cb, IntPtr.Zero);
        GC.KeepAlive(cb);
        return sb.ToString();
    }

    static string Clean(string s) { return s.Replace('\t', ' ').Replace('\r', ' ').Replace('\n', ' '); }

    static bool Elevated(IntPtr process)
    {
        IntPtr token;
        if (!OpenProcessToken(process, 0x0008 /* TOKEN_QUERY */, out token)) return true;
        int elevated, returned;
        bool ok = GetTokenInformation(token, 20 /* TokenElevation */, out elevated, 4, out returned);
        CloseHandle(token);
        return ok && elevated != 0;
    }

    /// O Windows (UIPI) impede um programa comum de mandar teclas e cliques
    /// para um programa elevado. Melhor avisar do que "clicar" sem efeito.
    public static void EnsureReachable(IntPtr h)
    {
        if (Elevated(GetCurrentProcess())) return;
        uint pid;
        GetWindowThreadProcessId(h, out pid);
        IntPtr process = OpenProcess(0x1000 /* QUERY_LIMITED_INFORMATION */, false, pid);
        bool blocked = process == IntPtr.Zero || Elevated(process);
        if (process != IntPtr.Zero) CloseHandle(process);
        if (blocked)
            throw new Exception("a janela é de um programa rodando como administrador (ou protegido); "
                + "o Windows não deixa um programa comum controlá-la. Abra o Ultron como administrador "
                + "ou o outro programa sem elevação.");
    }

    static void EnsureWindow(IntPtr h)
    {
        if (!IsWindow(h)) throw new Exception("a janela não existe mais");
    }

    public static void Focus(IntPtr h)
    {
        EnsureWindow(h);
        if (IsIconic(h)) ShowWindow(h, 9); // SW_RESTORE
        if (GetForegroundWindow() == h) return;
        // Uma entrada sintética libera o "foreground lock": o Windows só deixa
        // trocar a janela da frente quem gerou a última entrada.
        Send(new INPUT[] { Key(0x12, 0, 0), Key(0x12, 0, KEYEVENTF_KEYUP) }, false);
        SetForegroundWindow(h);
        if (GetForegroundWindow() != h)
        {
            uint ignored;
            uint other = GetWindowThreadProcessId(GetForegroundWindow(), out ignored);
            uint me = GetCurrentThreadId();
            AttachThreadInput(me, other, true);
            BringWindowToTop(h);
            SetForegroundWindow(h);
            AttachThreadInput(me, other, false);
        }
        for (int i = 0; i < 20 && GetForegroundWindow() != h; i++) Thread.Sleep(25);
        if (GetForegroundWindow() != h)
            throw new Exception("o Windows não deixou trazer a janela para a frente");
    }

    /// Clique em (x, y) relativo à área interna da janela.
    public static void ClickAt(IntPtr h, int x, int y)
    {
        EnsureWindow(h);
        var p = new POINT { X = x, Y = y };
        ClientToScreen(h, ref p);
        ClickScreen(h, p.X, p.Y);
    }

    /// Clique em coordenada da tela, com a janela na frente.
    public static void ClickScreen(IntPtr h, int x, int y)
    {
        EnsureReachable(h);
        Focus(h);
        SetCursorPos(x, y);
        Thread.Sleep(30);
        Send(new INPUT[] { Mouse(MOUSEEVENTF_LEFTDOWN), Mouse(MOUSEEVENTF_LEFTUP) }, true);
    }

    /// Digita como um teclado Unicode: acentos e símbolos sem escape
    /// (`+`, `^`, `%`, `{`... não viram atalhos como no SendKeys).
    public static void TypeText(IntPtr h, string text)
    {
        EnsureReachable(h);
        Focus(h);
        Thread.Sleep(80);
        var inputs = new List<INPUT>();
        foreach (char c in text.Replace("\r\n", "\n"))
        {
            if (c == '\n' || c == '\t')
            {
                ushort vk = (ushort)(c == '\n' ? 0x0D : 0x09);
                inputs.Add(Key(vk, 0, 0));
                inputs.Add(Key(vk, 0, KEYEVENTF_KEYUP));
            }
            else
            {
                inputs.Add(Key(0, (ushort)c, KEYEVENTF_UNICODE));
                inputs.Add(Key(0, (ushort)c, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
        // Em blocos, para o programa acompanhar.
        for (int i = 0; i < inputs.Count; i += 64)
        {
            Send(inputs.GetRange(i, Math.Min(64, inputs.Count - i)).ToArray(), true);
            Thread.Sleep(10);
        }
    }

    /// Chama `method` em `target` numa thread à parte e espera até `ms`.
    /// O Invoke da UI Automation fica preso enquanto um diálogo modal aberto
    /// pelo clique estiver na tela; nesse caso o clique já aconteceu.
    public static bool CallWithTimeout(object target, string method, int ms)
    {
        MethodInfo m = target.GetType().GetMethod(method, Type.EmptyTypes);
        if (m == null) throw new Exception("método indisponível: " + method);
        Exception error = null;
        var thread = new Thread(delegate ()
        {
            try { m.Invoke(target, null); }
            catch (TargetInvocationException e) { error = e.InnerException ?? e; }
            catch (Exception e) { error = e; }
        });
        thread.IsBackground = true;
        thread.Start();
        bool finished = thread.Join(ms);
        if (finished && error != null) throw error;
        return finished;
    }

    static INPUT Key(ushort vk, ushort scan, uint flags)
    {
        var input = new INPUT { type = 1 };
        input.u.ki = new KEYBDINPUT { vk = vk, scan = scan, flags = flags };
        return input;
    }

    static INPUT Mouse(uint flags)
    {
        var input = new INPUT { type = 0 };
        input.u.mi = new MOUSEINPUT { flags = flags };
        return input;
    }

    static void Send(INPUT[] inputs, bool strict)
    {
        uint sent = SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(INPUT)));
        if (strict && sent != inputs.Length)
            throw new Exception("o Windows recusou a entrada simulada (tela bloqueada ou janela de administrador?)");
    }
}
