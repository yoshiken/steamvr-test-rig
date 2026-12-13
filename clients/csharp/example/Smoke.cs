// A smoke test of the C# client against a real (isolated) SteamVR:
//   csc -out:smoke.exe example\Smoke.cs SteamVrTestRig.cs && smoke.exe <steamvr-test-rig.exe>
// The rig's own scene-app stands in for the app under test.

using System;
using System.Collections.Generic;
using SteamVrTestRig;

static class Smoke
{
    static int Main(string[] args)
    {
        if (args.Length < 1)
        {
            Console.Error.WriteLine("usage: smoke <steamvr-test-rig.exe>");
            return 2;
        }
        var exe = args[0];
        using var rig = Rig.Serve(exe, "--render", "320x320");
        Check(rig.Ready["env"]["VR_PATHREG_OVERRIDE"].AsString() != null, "the ready line has the environment");

        rig.Start(scene: false);
        // A copy under another name: SteamVR keys apps by program name, and the rig has its own.
        var dir = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "steamvr-test-rig-smoke");
        System.IO.Directory.CreateDirectory(dir);
        var app = System.IO.Path.Combine(dir, "scene-app.exe");
        System.IO.File.Copy(exe, app, true);
        rig.Launch(app, "scene-app", "--color", "200,0,0", "--pulse", "100", "--detached");
        var scene = rig.WaitForScene(30000);
        Check(scene["app"]["running"].AsBool(), "the app runs: " + scene);
        Check(scene.At("devices.0.model").AsString() == "Index", "the headset is an Index: " + scene);

        rig.Head(new[] { 0f, 1.6f, 0f }, new[] { 0f, 1.6f, -1f });
        var shown = rig.Wait(
            new { cmd = "capture" },
            new Dictionary<string, object> { ["center"] = new { within = new object[] { new[] { 200, 0, 0 }, 40 } } },
            10000);
        Check(shown["center"].AsColor()[0] > 150, "the headset shows the app's red: " + shown);

        var buzz = rig.Wait(
            new { cmd = "haptics" },
            new Dictionary<string, object> { ["right.count"] = new { gt = 0 } });
        Check(buzz["right"]["amplitude"].AsDouble() > 0, "the right hand vibrated: " + buzz);

        rig.Send(new { cmd = "controllers", type = "vive" });
        var state = rig.State();
        var right = FindHand(state, "right");
        Check(right["controller_type"].AsString() == "vive_controller", "switched to Vive wands: " + right);

        try
        {
            rig.Send(new { cmd = "overlay" });
            Check(false, "a bad command throws");
        }
        catch (RigException e)
        {
            Check(e.Answer["ok"].IsNull == false && !e.Answer["ok"].AsBool(), "the answer comes with the exception");
        }

        Check(Json.Parse("{\"a\":[1,2.5,\"x\u0041\"],\"b\":null}").At("a.2").AsString() == "xA", "JSON reads escapes");
        Check(Json.From(new { a = 1, b = new[] { true } }).ToString() == "{\"a\":1,\"b\":[true]}", "JSON writes");
        Console.WriteLine("smoke: all good");
        return 0;
    }

    static Json FindHand(Json state, string hand)
    {
        var devices = state["devices"];
        for (var i = 0; i < devices.Count; i++)
            if (devices[i]["hand"].AsString() == hand)
                return devices[i];
        throw new Exception("no " + hand + " hand: " + state);
    }

    static void Check(bool ok, string what)
    {
        Console.WriteLine((ok ? "ok    " : "FAIL  ") + what);
        if (!ok)
            throw new Exception("failed: " + what);
    }
}
