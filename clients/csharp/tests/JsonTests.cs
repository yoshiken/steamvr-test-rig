// Unit tests of the client's JSON (no SteamVR): build and run with
//   csc -langversion:9 -out:target\json-tests.exe clients\csharp\SteamVrTestRig.cs clients\csharp\tests\JsonTests.cs
//   target\json-tests.exe
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Threading;
using SteamVrTestRig;

static class JsonTests
{
    static int failed;
    static int passed;

    static void Check(bool ok, string what)
    {
        if (ok)
        {
            passed++;
            return;
        }
        failed++;
        Console.WriteLine("FAIL: " + what);
    }

    static void Same(object got, object want, string what) =>
        Check(Equals(got, want), what + ": got " + (got ?? "null") + ", want " + (want ?? "null"));

    static bool Rejects(string text) => !Json.TryParse(text, out var v) && v.IsNull;

    static int Main()
    {
        Parsing();
        Escapes();
        Numbers();
        Invalid();
        MissingAndPaths();
        Writing();
        Building();
        AnotherCulture();
        Console.WriteLine($"{passed} passed, {failed} failed");
        return failed == 0 ? 0 : 1;
    }

    static void Parsing()
    {
        var j = Json.Parse(" {\"ok\": true, \"id\" :7, \"n\":null, \"a\":[1, [2], {}], \"s\":\"x\"} \r\n");
        Same(j.Kind, JsonKind.Object, "object");
        Same(j["ok"].AsBool(), true, "bool");
        Same(j["id"].AsDouble(), 7.0, "number");
        Same(j["n"].Kind, JsonKind.Null, "null");
        Same(j["a"].Count, 3, "array length");
        Same(j["a"][1][0].AsDouble(), 2.0, "nested array");
        Same(j["a"][2].Kind, JsonKind.Object, "empty object");
        Same(j["a"][2].Count, 0, "empty object count");
        Same(j["s"].AsString(), "x", "string");
        Same(string.Join(",", j.Keys), "ok,id,n,a,s", "keys in order");
        Same(Json.Parse("[]").Count, 0, "empty array");
        Same(Json.Parse("{\"k\":1,\"k\":2}")["k"].AsDouble(), 2.0, "the last of repeated keys");
        // Asking the wrong kind gives a neutral value, not an exception.
        Same(j["s"].AsDouble(), double.NaN, "a string as a number");
        Same(j["id"].AsString(), null, "a number as a string");
        Same(j["id"].AsBool(), false, "a number as a bool");
        Same(j["id"].Count, 0, "a number's count");
    }

    static void Escapes()
    {
        var s = Json.Parse("\"q\\\" b\\\\ s\\/ \\b\\f\\n\\r\\t \\u00e9\\u0041 \\uD83D\\uDE00\"").AsString();
        Same(s, "q\" b\\ s/ \b\f\n\r\t éA \U0001F600", "escapes, \\u and a surrogate pair");
        Same(Json.Parse("\"日本語\"").AsString(), "日本語", "raw non-ASCII");
        Check(Rejects("\"\\x\""), "an unknown escape");
        Check(Rejects("\"\\u12\""), "a short \\u");
        Check(Rejects("\"\\u00zz\""), "a \\u that is not hex");
        Check(Rejects("\"open"), "an unterminated string");
    }

    static void Numbers()
    {
        Same(Json.Parse("-0.5").AsDouble(), -0.5, "negative fraction");
        Same(Json.Parse("1e3").AsDouble(), 1000.0, "exponent");
        Same(Json.Parse("2.5E-2").AsDouble(), 0.025, "negative exponent");
        Same(Json.Parse("[1,-2]")[1].AsDouble(), -2.0, "in an array");
        Check(Rejects("-"), "a lone minus");
        Check(Rejects("1.2.3"), "two points");
        Check(Rejects("1e"), "an empty exponent");
    }

    static void Invalid()
    {
        foreach (var text in new[] { "", "   ", "{", "[1,", "[1 2]", "{\"a\" 1}", "{a:1}", "{\"a\":1,}", "tru", "nul", "1 2", "{}x", "@" })
            Check(Rejects(text), "rejects " + Show(text));
        Check(Rejects(null), "rejects null text");
        try
        {
            Json.Parse("{");
            Check(false, "Parse throws on bad JSON");
        }
        catch (FormatException e)
        {
            Check(e.Message.Contains("{"), "the message shows the text");
        }
    }

    static void MissingAndPaths()
    {
        var j = Json.Parse("{\"scene\":{\"pid\":42,\"list\":[{\"x\":1},{\"x\":2}]},\"0\":\"zero\"}");
        Same(j.At("scene.pid").AsDouble(), 42.0, "a path");
        Same(j.At("scene.list.1.x").AsDouble(), 2.0, "an index in a path");
        Same(j.At("0").AsString(), "zero", "a digit key on an object");
        Check(j.At("scene.nope.deeper").IsNull, "a missing path is null");
        Check(j.At("scene.list.9.x").IsNull, "an index past the end is null");
        Check(j.At("scene.list.-1").IsNull, "a negative index is null");
        Check(j["scene"]["list"][-1].IsNull, "a negative index");
        Check(j["missing"]["deeper"][3].IsNull, "missing all the way down");
        Same(Json.Parse("[1,2,3]").AsColor().Length, 3, "a color");
        Same(Json.Parse("[0,128,255]").AsColor()[1], (byte)128, "a color's green");
    }

    static void Writing()
    {
        Same(Json.From("a\"b\\c\n\r\t\u0001\u001f é").ToString(), "\"a\\\"b\\\\c\\n\\r\\t\\u0001\\u001f é\"", "escaped when written");
        Same(Json.From(double.NaN).ToString(), "null", "NaN is null");
        Same(Json.From(double.PositiveInfinity).ToString(), "null", "infinity is null");
        Same(Json.From(1e21).ToString(), "1E+21", "a large number");
        Same(Json.From(0.1).ToString(), "0.1", "a short decimal");
        var text = "{\"a\":[1,2.5,-3E-05,true,false,null,\"s\\u0001\"],\"b\":{\"c\":{}},\"d\":[]}";
        var once = Json.Parse(text).ToString();
        Same(Json.Parse(once).ToString(), once, "a round trip is stable");
        Same(Json.Parse(once).At("a.2").AsDouble(), -3e-5, "a round trip keeps numbers");
        Same(Json.Parse(once).At("a.6").AsString(), "s\u0001", "a round trip keeps strings");
    }

    enum Kind { Index, Vive }

    static void Building()
    {
        var j = Json.From(new
        {
            cmd = "hand",
            from = new[] { 0.2f, 1.2f, -0.3f },
            trigger = true,
            id = 3L,
            kind = Kind.Vive,
            nothing = (string)null,
            letter = 'x',
            until = new Dictionary<string, object> { ["right.count"] = new Dictionary<string, object> { ["gt"] = 0 } },
            keys = new Dictionary<int, string> { [1] = "one" },
            list = new List<object> { 1, "two", null },
        });
        Same(j["cmd"].AsString(), "hand", "a string property");
        Same(j["from"].Count, 3, "a float array");
        Check(Math.Abs(j["from"][1].AsDouble() - 1.2) < 1e-6, "a float");
        Same(j["trigger"].AsBool(), true, "a bool property");
        Same(j["id"].AsDouble(), 3.0, "a long");
        Same(j["kind"].AsString(), "Vive", "an enum is its name");
        Check(j["nothing"].IsNull && j.Count == 10, "a null property is kept as null");
        Same(j["letter"].AsString(), "x", "a char");
        Same(j.At("until.right.count").IsNull, true, "dots in a key are not a path");
        Same(j["until"]["right.count"]["gt"].AsDouble(), 0.0, "a nested dictionary");
        Same(j["keys"]["1"].AsString(), "one", "a dictionary with number keys");
        Same(j["list"][1].AsString(), "two", "a list");
        Check(j["list"][2].IsNull, "null in a list");
        Same(Json.From(j), j, "a Json is itself");
        Same(Json.From((decimal)2.5).AsDouble(), 2.5, "a decimal");
        Same(Json.From(byte.MaxValue).AsDouble(), 255.0, "a byte");
        Same(Json.From(new object()).ToString(), "{}", "an object without properties");
    }

    static void AnotherCulture()
    {
        var before = Thread.CurrentThread.CurrentCulture;
        try
        {
            // Decimal commas must not leak into the protocol.
            Thread.CurrentThread.CurrentCulture = new CultureInfo("de-DE");
            Same(Json.From(new { x = 1.5 }).ToString(), "{\"x\":1.5}", "written with a point");
            Same(Json.Parse("[1.5]")[0].AsDouble(), 1.5, "read with a point");
            Same(Json.From(new Dictionary<double, int> { [0.5] = 1 }).ToString(), "{\"0.5\":1}", "number keys with a point");
        }
        finally
        {
            Thread.CurrentThread.CurrentCulture = before;
        }
    }

    static string Show(string s) => s == null ? "null" : "'" + s + "'";
}
