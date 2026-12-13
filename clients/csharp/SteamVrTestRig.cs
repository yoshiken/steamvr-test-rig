// A C# client for steamvr-test-rig: one file, no dependencies (C# 9, .NET Standard 2.0 /
// .NET Framework 4.7.2 / Unity). Copy it into a test project.
//
//     using var rig = SteamVrTestRig.Rig.Serve(@"C:\tools\steamvr-test-rig\steamvr-test-rig.exe");
//     rig.Start(scene: false);
//     rig.Launch(@"C:\build\App.exe", "--some-flag");
//     rig.WaitForScene();
//     rig.Head(new[] { 0f, 1.6f, 0f }, new[] { 0f, 1.6f, -1f });
//     var shot = rig.Capture("shot.png");
//
// Commands are anonymous objects, dictionaries or Json values, as in the README. Send throws
// RigException when the rig answers "ok": false; the exception carries the answer (with the
// last lines of SteamVR's logs).

using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Text;

namespace SteamVrTestRig
{
    /// <summary>A running <c>steamvr-test-rig serve</c>: an isolated SteamVR with a virtual
    /// headset, hands and trackers. Dispose stops it (and every SteamVR process).</summary>
    public sealed class Rig : IDisposable
    {
        /// <summary>The protocol version this client speaks.</summary>
        public const int Protocol = 1;

        private readonly Process _process;
        private readonly StreamWriter _stdin;
        private readonly StreamReader _stdout;
        private long _next;
        private bool _stopped;

        /// <summary>The ready line: <c>env</c>, <c>root</c>, <c>logs</c>, <c>protocol</c>.</summary>
        public Json Ready { get; }

        /// <summary>The environment the app under test needs (Launch passes it on itself).</summary>
        public IReadOnlyDictionary<string, string> Env { get; }

        private Rig(Process process, Json ready)
        {
            _process = process;
            _stdin = process.StandardInput;
            _stdout = process.StandardOutput;
            Ready = ready;
            var env = new Dictionary<string, string>();
            foreach (var key in ready["env"].Keys)
                env[key] = ready["env"][key].AsString();
            Env = env;
        }

        /// <summary>Starts <c>serve</c> and reads its ready line. <paramref name="args"/> go
        /// after <c>serve</c> (<c>--root DIR</c>, <c>--render WxH</c>, <c>--visible</c>, …).</summary>
        public static Rig Serve(string exe, params string[] args)
        {
            var info = new ProcessStartInfo(exe)
            {
                Arguments = "serve " + JoinArgs(args),
                UseShellExecute = false,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                CreateNoWindow = true,
                StandardOutputEncoding = new UTF8Encoding(false),
            };
            var process = Process.Start(info) ?? throw new RigException("could not start " + exe, null);
            process.StandardInput.AutoFlush = true;
            while (true)
            {
                var line = process.StandardOutput.ReadLine();
                if (line == null)
                {
                    process.WaitForExit();
                    throw new RigException(
                        $"steamvr-test-rig exited ({process.ExitCode}) before it was ready: is SteamVR running already?",
                        null);
                }
                if (!Json.TryParse(line, out var ready) || !ready["ready"].AsBool())
                    continue;
                var protocol = (int)ready["protocol"].AsDouble();
                if (protocol != Protocol)
                {
                    process.Kill();
                    throw new RigException(
                        $"steamvr-test-rig speaks protocol {protocol}, this client {Protocol}", ready);
                }
                return new Rig(process, ready);
            }
        }

        /// <summary>Sends one command and returns the answer; throws on <c>"ok": false</c>.</summary>
        public Json Send(object command)
        {
            var answer = TrySend(command);
            if (!answer["ok"].AsBool())
                throw new RigException(answer["error"].AsString() ?? "the rig failed", answer);
            return answer;
        }

        /// <summary>Sends one command and returns the answer, failed or not.</summary>
        public Json TrySend(object command)
        {
            var id = ++_next;
            var json = Json.From(command);
            if (json.Kind != JsonKind.Object)
                throw new ArgumentException("a command is an object with \"cmd\"");
            var fields = new Dictionary<string, object>();
            foreach (var key in json.Keys)
                fields[key] = json[key];
            fields["id"] = id;
            _stdin.WriteLine(Json.From(fields).ToString());
            while (true)
            {
                var line = _stdout.ReadLine() ?? throw new RigException("the rig quit", null);
                // OpenVR may print to stdout too: only the answer with our id counts.
                if (Json.TryParse(line, out var answer) && answer["id"].Kind == JsonKind.Number
                    && (long)answer["id"].AsDouble() == id)
                    return answer;
            }
        }

        /// <summary>Starts SteamVR and waits for the devices.</summary>
        public Json Start(bool scene = true, string controllers = "index", int timeoutMs = 30000) =>
            Send(new { cmd = "start", scene, controllers, timeout_ms = timeoutMs });

        /// <summary>Starts the app under test with the isolated SteamVR's environment.</summary>
        public Json Launch(string exe, params string[] args) =>
            Send(new { cmd = "launch", exe, args });

        /// <summary>Repeats <paramref name="query"/> until its answer meets
        /// <paramref name="until"/> (paths such as <c>"scene.launched"</c> to values or tests:
        /// see the README).</summary>
        public Json Wait(object query, IDictionary<string, object> until, int timeoutMs = 10000) =>
            Send(new Dictionary<string, object>
            {
                ["cmd"] = "wait",
                ["query"] = query,
                ["until"] = until,
                ["timeout_ms"] = timeoutMs,
            });

        /// <summary>Waits until the launched app is SteamVR's scene app.</summary>
        public Json WaitForScene(int timeoutMs = 120000) =>
            Wait(new { cmd = "state" }, new Dictionary<string, object> { ["scene.launched"] = true }, timeoutMs);

        /// <summary>The dashboard, the scene app, the launched app and every device.</summary>
        public Json State() => Send(new { cmd = "state" });

        /// <summary>Puts the headset at <paramref name="from"/> looking at <paramref name="at"/>.</summary>
        public Json Head(float[] from, float[] at) => Send(new { cmd = "head", from, at });

        /// <summary>What the headset shows to the left eye: mean colors (and a PNG when
        /// <paramref name="path"/> is given).</summary>
        public Json Capture(string path = null, float[][] regions = null) =>
            Send(new Dictionary<string, object>
            {
                ["cmd"] = "capture",
                ["path"] = path,
                ["regions"] = regions ?? new float[0][],
            });

        /// <summary>Stops SteamVR and the rig.</summary>
        public void Dispose()
        {
            if (_stopped)
                return;
            _stopped = true;
            try
            {
                _stdin.WriteLine("{\"cmd\":\"stop\"}");
                _stdin.Close();
            }
            catch (IOException)
            {
            }
            if (!_process.WaitForExit(30000))
                _process.Kill();
            _process.Dispose();
        }

        private static string JoinArgs(string[] args)
        {
            var sb = new StringBuilder();
            foreach (var a in args)
            {
                if (sb.Length > 0)
                    sb.Append(' ');
                sb.Append(a.IndexOfAny(new[] { ' ', '"' }) < 0 ? a : "\"" + a.Replace("\"", "\\\"") + "\"");
            }
            return sb.ToString();
        }
    }

    /// <summary>The rig answered <c>"ok": false</c>.</summary>
    public sealed class RigException : Exception
    {
        /// <summary>The answer (<c>error</c>, <c>logs</c>), if there was one.</summary>
        public Json Answer { get; }

        public RigException(string message, Json answer)
            : base(answer != null && answer["logs"].Kind == JsonKind.Object ? message + "\n" + Tail(answer["logs"]) : message)
        {
            Answer = answer;
        }

        private static string Tail(Json logs)
        {
            var sb = new StringBuilder();
            foreach (var name in logs.Keys)
            {
                var lines = logs[name];
                if (lines.Kind != JsonKind.Array || lines.Count == 0)
                    continue;
                sb.Append("--- ").Append(name).Append('\n');
                for (var i = 0; i < lines.Count; i++)
                    sb.Append(lines[i].AsString()).Append('\n');
            }
            return sb.ToString();
        }
    }

    /// <summary>The kinds of JSON value.</summary>
    public enum JsonKind { Null, Bool, Number, String, Array, Object }

    /// <summary>A JSON value. Reading a missing key or index gives null, never throws.</summary>
    public sealed class Json
    {
        private static readonly Json Missing = new Json(JsonKind.Null, null);
        private readonly object _value;

        public JsonKind Kind { get; }

        private Json(JsonKind kind, object value)
        {
            Kind = kind;
            _value = value;
        }

        public Json this[string key] =>
            Kind == JsonKind.Object && ((Dictionary<string, Json>)_value).TryGetValue(key, out var v) ? v : Missing;

        public Json this[int index] =>
            Kind == JsonKind.Array && index >= 0 && index < ((List<Json>)_value).Count ? ((List<Json>)_value)[index] : Missing;

        /// <summary>Follows a path of keys and indices joined by dots (<c>"scene.pid"</c>).</summary>
        public Json At(string path)
        {
            var v = this;
            foreach (var part in path.Split('.'))
                v = int.TryParse(part, NumberStyles.None, CultureInfo.InvariantCulture, out var i) && v.Kind == JsonKind.Array ? v[i] : v[part];
            return v;
        }

        public IEnumerable<string> Keys =>
            Kind == JsonKind.Object ? ((Dictionary<string, Json>)_value).Keys : (IEnumerable<string>)new string[0];

        public int Count =>
            Kind == JsonKind.Array ? ((List<Json>)_value).Count : Kind == JsonKind.Object ? ((Dictionary<string, Json>)_value).Count : 0;

        public bool IsNull => Kind == JsonKind.Null;
        public bool AsBool() => Kind == JsonKind.Bool && (bool)_value;
        public double AsDouble() => Kind == JsonKind.Number ? (double)_value : double.NaN;
        public string AsString() => Kind == JsonKind.String ? (string)_value : null;

        /// <summary>An RGB triple such as <c>center</c>, as bytes.</summary>
        public byte[] AsColor()
        {
            var c = new byte[Count];
            for (var i = 0; i < c.Length; i++)
                c[i] = (byte)this[i].AsDouble();
            return c;
        }

        // ---- building

        /// <summary>A JSON value from a Json, string, bool, number, null, dictionary, list,
        /// array, or an object's public properties (anonymous objects).</summary>
        public static Json From(object o)
        {
            switch (o)
            {
                case null: return new Json(JsonKind.Null, null);
                case Json j: return j;
                case string s: return new Json(JsonKind.String, s);
                case bool b: return new Json(JsonKind.Bool, b);
                case char c: return new Json(JsonKind.String, c.ToString());
                case Enum e: return new Json(JsonKind.String, e.ToString());
                case IDictionary d:
                {
                    var m = new Dictionary<string, Json>();
                    foreach (DictionaryEntry kv in d)
                        m[Convert.ToString(kv.Key, CultureInfo.InvariantCulture)] = From(kv.Value);
                    return new Json(JsonKind.Object, m);
                }
                case IEnumerable list:
                {
                    var a = new List<Json>();
                    foreach (var item in list)
                        a.Add(From(item));
                    return new Json(JsonKind.Array, a);
                }
            }
            if (o is IConvertible conv && IsNumber(o))
                return new Json(JsonKind.Number, conv.ToDouble(CultureInfo.InvariantCulture));
            var fields = new Dictionary<string, Json>();
            foreach (var p in o.GetType().GetProperties(BindingFlags.Public | BindingFlags.Instance))
                if (p.GetIndexParameters().Length == 0)
                    fields[p.Name] = From(p.GetValue(o, null));
            return new Json(JsonKind.Object, fields);
        }

        private static bool IsNumber(object o) =>
            o is sbyte || o is byte || o is short || o is ushort || o is int || o is uint || o is long
            || o is ulong || o is float || o is double || o is decimal;

        // ---- writing

        public override string ToString()
        {
            var sb = new StringBuilder();
            Write(sb);
            return sb.ToString();
        }

        private void Write(StringBuilder sb)
        {
            switch (Kind)
            {
                case JsonKind.Null: sb.Append("null"); break;
                case JsonKind.Bool: sb.Append((bool)_value ? "true" : "false"); break;
                case JsonKind.Number:
                {
                    var d = (double)_value;
                    sb.Append(double.IsNaN(d) || double.IsInfinity(d) ? "null" : d.ToString("R", CultureInfo.InvariantCulture));
                    break;
                }
                case JsonKind.String: WriteString(sb, (string)_value); break;
                case JsonKind.Array:
                {
                    sb.Append('[');
                    var first = true;
                    foreach (var v in (List<Json>)_value)
                    {
                        if (!first) sb.Append(',');
                        first = false;
                        v.Write(sb);
                    }
                    sb.Append(']');
                    break;
                }
                case JsonKind.Object:
                {
                    sb.Append('{');
                    var first = true;
                    foreach (var kv in (Dictionary<string, Json>)_value)
                    {
                        if (!first) sb.Append(',');
                        first = false;
                        WriteString(sb, kv.Key);
                        sb.Append(':');
                        kv.Value.Write(sb);
                    }
                    sb.Append('}');
                    break;
                }
            }
        }

        private static void WriteString(StringBuilder sb, string s)
        {
            sb.Append('"');
            foreach (var c in s)
            {
                switch (c)
                {
                    case '"': sb.Append("\\\""); break;
                    case '\\': sb.Append("\\\\"); break;
                    case '\n': sb.Append("\\n"); break;
                    case '\r': sb.Append("\\r"); break;
                    case '\t': sb.Append("\\t"); break;
                    default:
                        if (c < 0x20)
                            sb.Append("\\u").Append(((int)c).ToString("x4", CultureInfo.InvariantCulture));
                        else
                            sb.Append(c);
                        break;
                }
            }
            sb.Append('"');
        }

        // ---- reading

        /// <summary>Parses JSON text; false if it is not JSON.</summary>
        public static bool TryParse(string text, out Json value)
        {
            value = Missing;
            if (text == null)
                return false;
            var p = new Parser(text);
            try
            {
                value = p.Value();
                p.Space();
                if (p.AtEnd)
                    return true;
            }
            catch (FormatException)
            {
            }
            value = Missing;
            return false;
        }

        /// <summary>Parses JSON text or throws FormatException.</summary>
        public static Json Parse(string text) =>
            TryParse(text, out var v) ? v : throw new FormatException("not JSON: " + text);

        private sealed class Parser
        {
            private readonly string _s;
            private int _i;

            public Parser(string s) => _s = s;

            public bool AtEnd => _i >= _s.Length;

            public void Space()
            {
                while (_i < _s.Length && char.IsWhiteSpace(_s[_i]))
                    _i++;
            }

            private char Peek() => _i < _s.Length ? _s[_i] : throw new FormatException("unexpected end");

            private void Expect(string word)
            {
                if (string.CompareOrdinal(_s, _i, word, 0, word.Length) != 0)
                    throw new FormatException("expected " + word);
                _i += word.Length;
            }

            public Json Value()
            {
                Space();
                switch (Peek())
                {
                    case '{': return Object();
                    case '[': return Array();
                    case '"': return new Json(JsonKind.String, String());
                    case 't': Expect("true"); return new Json(JsonKind.Bool, true);
                    case 'f': Expect("false"); return new Json(JsonKind.Bool, false);
                    case 'n': Expect("null"); return new Json(JsonKind.Null, null);
                    default: return Number();
                }
            }

            private Json Object()
            {
                _i++;
                var m = new Dictionary<string, Json>();
                Space();
                if (Peek() == '}')
                {
                    _i++;
                    return new Json(JsonKind.Object, m);
                }
                while (true)
                {
                    Space();
                    if (Peek() != '"')
                        throw new FormatException("expected a key");
                    var key = String();
                    Space();
                    Expect(":");
                    m[key] = Value();
                    Space();
                    var c = Peek();
                    _i++;
                    if (c == '}')
                        return new Json(JsonKind.Object, m);
                    if (c != ',')
                        throw new FormatException("expected , or }");
                }
            }

            private Json Array()
            {
                _i++;
                var a = new List<Json>();
                Space();
                if (Peek() == ']')
                {
                    _i++;
                    return new Json(JsonKind.Array, a);
                }
                while (true)
                {
                    a.Add(Value());
                    Space();
                    var c = Peek();
                    _i++;
                    if (c == ']')
                        return new Json(JsonKind.Array, a);
                    if (c != ',')
                        throw new FormatException("expected , or ]");
                }
            }

            private string String()
            {
                _i++;
                var sb = new StringBuilder();
                while (true)
                {
                    var c = Peek();
                    _i++;
                    if (c == '"')
                        return sb.ToString();
                    if (c != '\\')
                    {
                        sb.Append(c);
                        continue;
                    }
                    var e = Peek();
                    _i++;
                    switch (e)
                    {
                        case '"': sb.Append('"'); break;
                        case '\\': sb.Append('\\'); break;
                        case '/': sb.Append('/'); break;
                        case 'b': sb.Append('\b'); break;
                        case 'f': sb.Append('\f'); break;
                        case 'n': sb.Append('\n'); break;
                        case 'r': sb.Append('\r'); break;
                        case 't': sb.Append('\t'); break;
                        case 'u':
                            if (_i + 4 > _s.Length)
                                throw new FormatException("short \\u escape");
                            sb.Append((char)int.Parse(_s.Substring(_i, 4), NumberStyles.HexNumber, CultureInfo.InvariantCulture));
                            _i += 4;
                            break;
                        default: throw new FormatException("bad escape");
                    }
                }
            }

            private Json Number()
            {
                var start = _i;
                while (_i < _s.Length && "+-0123456789.eE".IndexOf(_s[_i]) >= 0)
                    _i++;
                if (start == _i
                    || !double.TryParse(_s.Substring(start, _i - start), NumberStyles.Float, CultureInfo.InvariantCulture, out var d))
                    throw new FormatException("bad number");
                return new Json(JsonKind.Number, d);
            }
        }
    }
}
