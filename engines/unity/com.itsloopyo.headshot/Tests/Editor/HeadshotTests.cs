// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The package in the editor: the pose on Unity's axes, a recording's frames pushed in through
// HeadshotSession giving the native tracker's golden (crates/headshot-native/tests/data/shake-golden.json,
// as crates/headshot-engine/tests/session.rs holds the C functions to it), a tracker's reticle marking where
// the aim falls only while the head moves the view, a tracker handing on the centre levelled by the camera's tilt,
// and a tracker in play mode freed when play mode ends. The golden and the levelled centre need HEADSHOT_REPLAY_HCR
// naming the golden's clip (a .hcr from tools/record_hcr.py).

using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using NUnit.Framework;
using UnityEngine;
using UnityEngine.TestTools;
using UnityEngine.UI;

namespace Itsloopyo.Headshot.Tests
{
    public class HeadshotTests
    {
        static void Near(Vector3 want, Vector3 got, string what) =>
            Assert.That((want - got).magnitude, Is.LessThan(1e-4f), $"{what}: want {want:F4}, got {got:F4}");

        [Test]
        public void ThePoseIsTurnedOntoUnitysAxesAsTheThreeJsMappingTurnsIt()
        {
            // Yaw 30: the view turns toward +x. Pitch 20: toward +y. Roll 10: up leans toward -x. Sway 5 cm: -x.
            // Heave 3 cm: +y. Surge 4 cm (back from the screen in OpenTrack's): -z, Unity's forward being +z.
            HeadshotTracker.ToUnity(new HeadshotPose { Yaw = 30 }, out _, out var turn);
            Near(new Vector3(0.5f, 0, 0.8660254f), turn * Vector3.forward, "yaw 30");
            HeadshotTracker.ToUnity(new HeadshotPose { Pitch = 20 }, out _, out turn);
            Near(new Vector3(0, 0.3420201f, 0.9396926f), turn * Vector3.forward, "pitch 20");
            HeadshotTracker.ToUnity(new HeadshotPose { Roll = 10 }, out _, out turn);
            Near(new Vector3(-0.1736482f, 0.9848077f, 0), turn * Vector3.up, "roll 10");
            HeadshotTracker.ToUnity(new HeadshotPose { X = 5, Y = 3, Z = 4 }, out var moved, out _);
            Near(new Vector3(-0.05f, 0.03f, -0.04f), moved, "x 5, y 3, z 4");
        }

        // A player whose camera sits below a rest pose that is not the identity, a scaled pivot and an offset under
        // it, with a gun collider in front of the camera on the player's body, a wall 4.9 m off along the aim, and a
        // crosshair at (7, 9) in a panel on a Screen Space Overlay canvas that a CanvasScaler scales by 2. The aim is
        // the camera as it stands before the head moves it.
        sealed class ReticleRig : IDisposable
        {
            public readonly Transform Body, Pivot;
            public readonly Camera Camera;
            public readonly Canvas Canvas;
            public readonly RectTransform Mark;
            public readonly HeadshotTracker Tracker;
            public readonly Vector3 AimFrom, AimForward;
            public static readonly Vector2 Stood = new Vector2(7, 9);
            readonly List<GameObject> made = new List<GameObject>();

            GameObject Make(string name, params Type[] components)
            {
                var o = new GameObject(name, components);
                made.Add(o);
                return o;
            }

            public ReticleRig()
            {
                Body = Make("Body", typeof(CharacterController)).transform;
                Body.SetPositionAndRotation(new Vector3(1, 2, 3), Quaternion.Euler(0, 30, 0));
                Pivot = new GameObject("Pivot").transform;
                Pivot.SetParent(Body, false);
                Pivot.localPosition = new Vector3(0, 0.5f, 0);
                Pivot.localRotation = Quaternion.Euler(10, 0, 0);
                Pivot.localScale = Vector3.one * 2;
                Camera = new GameObject("Camera").AddComponent<Camera>();
                Camera.transform.SetParent(Pivot, false);
                Camera.transform.localPosition = new Vector3(0.1f, 0, 0);
                Camera.transform.localRotation = Quaternion.Euler(0, 5, 0);
                AimFrom = Camera.transform.position;
                AimForward = Camera.transform.forward;
                var gun = new GameObject("Gun").AddComponent<BoxCollider>();
                gun.transform.SetParent(Body, false);
                gun.transform.SetPositionAndRotation(AimFrom + AimForward, Quaternion.LookRotation(AimForward));
                gun.size = Vector3.one * 0.2f;
                var wall = Make("Wall", typeof(BoxCollider));
                wall.transform.SetPositionAndRotation(AimFrom + AimForward * 5, Quaternion.LookRotation(AimForward));
                wall.GetComponent<BoxCollider>().size = new Vector3(20, 20, 0.2f);

                Canvas = Make("Canvas", typeof(Canvas), typeof(CanvasScaler)).GetComponent<Canvas>();
                Canvas.renderMode = RenderMode.ScreenSpaceOverlay;
                var scaler = Canvas.GetComponent<CanvasScaler>();
                scaler.uiScaleMode = CanvasScaler.ScaleMode.ConstantPixelSize;
                scaler.scaleFactor = 2;
                // (The scaler applies its factor as it is enabled.)
                scaler.enabled = false;
                scaler.enabled = true;
                var panel = new GameObject("Panel", typeof(RectTransform)).GetComponent<RectTransform>();
                panel.SetParent(Canvas.transform, false);
                panel.anchoredPosition = new Vector2(30, -20);
                Mark = new GameObject("Mark", typeof(RectTransform)).GetComponent<RectTransform>();
                Mark.SetParent(panel, false);
                Mark.sizeDelta = new Vector2(20, 20);
                Mark.anchoredPosition = Stood;

                // (A component added in edit mode is not enabled as in play: no session opens.)
                Tracker = Make("Tracker").AddComponent<HeadshotTracker>();
                Tracker.pivot = Pivot;
                Tracker.reticle = Mark;
                Physics.SyncTransforms();
            }

            public void Head(float yaw, float x = 0)
            {
                HeadshotTracker.ToUnity(new HeadshotPose { Yaw = yaw, X = x }, out Tracker.shownPosition, out Tracker.shownRotation);
                Tracker.Apply();
            }

            // Where the aim's point at distance falls in the picture the camera draws now.
            public Vector2 Want(float distance) => Camera.WorldToScreenPoint(AimFrom + AimForward * distance);

            // Where the crosshair's pivot is in the picture.
            public Vector2 Seen() => Canvas.renderMode == RenderMode.ScreenSpaceOverlay ? (Vector2)Mark.position : RectTransformUtility.WorldToScreenPoint(Camera, Mark.position);

            public void Dispose()
            {
                foreach (var o in made) UnityEngine.Object.DestroyImmediate(o);
            }
        }

        [Test]
        public void TheReticleIsLeftAloneWhileTheHeadDoesNotMoveTheView()
        {
            using (var rig = new ReticleRig())
            {
                rig.Head(0);
                rig.Head(0);
                Assert.AreEqual(ReticleRig.Stood, rig.Mark.anchoredPosition, "where the game put it");
                Assert.IsTrue(rig.Mark.gameObject.activeSelf);
                Assert.AreEqual(0f, rig.Tracker.aimDistance, "and no ray was cast");
            }
        }

        [Test]
        public void TheReticleMarksWhereTheAimFallsWhileTheHeadMovesTheViewAndGoesBackAfter()
        {
            using (var rig = new ReticleRig())
            {
                Assert.AreEqual(2f, rig.Canvas.scaleFactor, "the scaler scales the canvas");
                Assert.That(rig.Camera.pixelWidth, Is.GreaterThan(0), "the camera draws a picture");
                var middle = new Vector2(rig.Camera.pixelWidth, rig.Camera.pixelHeight) / 2;

                rig.Head(20, 5);
                Assert.That(rig.Tracker.aimDistance, Is.EqualTo(4.9f).Within(2e-3f), "the aim's ray passes the player's body and gun and stops at the wall");
                Vector2 want = rig.Want(4.9f);
                Assert.That((rig.Seen() - want).magnitude, Is.LessThan(0.5f), $"turned and leant, the reticle is on the aim's point: {rig.Seen()}, want {want}");
                Assert.That(Mathf.Abs(want.x - middle.x), Is.GreaterThan(0.1f * middle.x), $"and that is away from the middle: {want} of {middle}");

                rig.Head(150);
                Assert.IsFalse(rig.Mark.gameObject.activeSelf, "hidden with the aim behind the view");
                rig.Head(20, 5);
                Assert.IsTrue(rig.Mark.gameObject.activeSelf, "shown again once it is not");

                rig.Head(0);
                Assert.AreEqual(ReticleRig.Stood, rig.Mark.anchoredPosition, "back where the game put it with the view where it stood");
                Assert.IsTrue(rig.Mark.gameObject.activeSelf);

                UnityEngine.Object.DestroyImmediate(rig.Body.GetComponent<CharacterController>());
                rig.Head(20, 5);
                Assert.That(rig.Tracker.aimDistance, Is.EqualTo(0.9f).Within(2e-3f), "with no body on the player the gun is hit");
            }
        }

        [Test]
        public void TheAimScreenPointIsTheMiddleAtRestAndWhereTheAimFallsWhileTheHeadMovesTheView()
        {
            using (var rig = new ReticleRig())
            {
                // (A crosshair the game draws itself, which asks for the point.)
                rig.Tracker.reticle = null;
                var middle = rig.Camera.pixelRect.center;
                Assert.IsTrue(rig.Tracker.TryGetAimScreenPoint(out var at));
                Assert.AreEqual(middle, at, "the middle before the tracker moved anything");

                rig.Head(0);
                Assert.IsTrue(rig.Tracker.TryGetAimScreenPoint(out at));
                Assert.AreEqual(middle, at, "the middle with the view where it stood");
                Assert.AreEqual(0f, rig.Tracker.aimDistance, "and no ray was cast");

                rig.Head(20, 5);
                Assert.IsTrue(rig.Tracker.TryGetAimScreenPoint(out at));
                Assert.That(rig.Tracker.aimDistance, Is.EqualTo(4.9f).Within(2e-3f), "the aim's ray passes the player's body and gun and stops at the wall");
                Vector2 want = rig.Want(4.9f);
                Assert.That((at - want).magnitude, Is.LessThan(0.5f), $"turned and leant, the point is the aim's: {at}, want {want}");
                Assert.That(Mathf.Abs(want.x - middle.x), Is.GreaterThan(0.1f * middle.x), $"and that is away from the middle: {want} of {middle}");

                // (The game moves its player after the tracker's LateUpdate: the point follows, at the distance found.)
                var step = new Vector3(0.3f, 0, 0);
                rig.Body.position += step;
                Assert.IsTrue(rig.Tracker.TryGetAimScreenPoint(out at));
                want = rig.Camera.WorldToScreenPoint(rig.AimFrom + step + rig.AimForward * 4.9f);
                Assert.That((at - want).magnitude, Is.LessThan(0.5f), $"with the player moved since: {at}, want {want}");
                rig.Body.position -= step;

                rig.Tracker.reticle = rig.Mark;
                rig.Head(20, 5);
                Assert.IsTrue(rig.Tracker.TryGetAimScreenPoint(out at));
                Assert.That((at - rig.Seen()).magnitude, Is.LessThan(0.5f), $"where the reticle is put: {at}, the reticle {rig.Seen()}");
                rig.Tracker.reticle = null;

                rig.Head(150);
                Assert.IsFalse(rig.Tracker.TryGetAimScreenPoint(out _), "none with the aim behind the view");

                rig.Head(20, 5);
                rig.Tracker.Close();
                Assert.IsTrue(rig.Tracker.TryGetAimScreenPoint(out at));
                Assert.AreEqual(middle, at, "the middle once the tracker is closed");
            }
        }

        [Test]
        public void TheReticleOnAScreenSpaceCameraCanvasMarksWhereTheAimFalls()
        {
            using (var rig = new ReticleRig())
            {
                rig.Canvas.renderMode = RenderMode.ScreenSpaceCamera;
                rig.Canvas.worldCamera = rig.Camera;
                rig.Head(20, 5);
                Vector2 want = rig.Want(4.9f);
                Assert.That((rig.Seen() - want).magnitude, Is.LessThan(0.5f), $"on the aim's point: {rig.Seen()}, want {want}");
            }
        }

        [Test]
        public void ClosingTheTrackerPutsTheReticleBack()
        {
            using (var rig = new ReticleRig())
            {
                rig.Head(20, 5);
                rig.Head(150);
                Assert.IsFalse(rig.Mark.gameObject.activeSelf, "hidden with the aim behind the view");
                // (As disabling the component, or the session failing, closes it.)
                rig.Tracker.Close();
                Assert.AreEqual(ReticleRig.Stood, rig.Mark.anchoredPosition, "back where the game put it");
                Assert.IsTrue(rig.Mark.gameObject.activeSelf, "and shown again");
            }
        }

        [Test]
        public void AReticleTheGameHidIsNotShown()
        {
            using (var rig = new ReticleRig())
            {
                rig.Mark.gameObject.SetActive(false);
                rig.Head(150);
                rig.Head(20, 5);
                Assert.IsFalse(rig.Mark.gameObject.activeSelf, "still hidden with the aim in view");
                rig.Head(0);
                Assert.IsFalse(rig.Mark.gameObject.activeSelf, "and with the view where it stood");
            }
        }

        [Test]
        public void AReticleOnAWorldSpaceCanvasIsLeftAloneWithOneWarning()
        {
            using (var rig = new ReticleRig())
            {
                rig.Canvas.renderMode = RenderMode.WorldSpace;
                LogAssert.Expect(LogType.Warning, new Regex("World Space canvas"));
                rig.Head(20, 5);
                rig.Head(25, 5);
                Assert.AreEqual(ReticleRig.Stood, rig.Mark.anchoredPosition);
                LogAssert.NoUnexpectedReceived();
            }
        }

        static HeadshotEvent WaitFor(HeadshotSession session, HeadshotEventType type, int withinMs, List<HeadshotEvent> seen = null)
        {
            var until = DateTime.UtcNow.AddMilliseconds(withinMs);
            while (DateTime.UtcNow < until)
            {
                if (!session.TryNextEvent(out var e)) { Thread.Sleep(5); continue; }
                if (e.Type == type) return e;
                Assert.AreNotEqual(HeadshotEventType.Failed, e.Type, "the session failed: " + e.Message);
                seen?.Add(e);
            }
            Assert.Fail($"no {type} within {withinMs} ms");
            return default;
        }

        static string GoldenPath()
        {
            var package = UnityEditor.PackageManager.PackageInfo.FindForAssembly(typeof(HeadshotSession).Assembly);
            return Path.GetFullPath(Path.Combine(package.resolvedPath, "..", "..", "..", "crates", "headshot-native", "tests", "data", "shake-golden.json"));
        }

        [Test]
        public void TheLockOnScreenSpeaksThePlayersLanguageUnlessGivenWords()
        {
            var on = new GameObject("lock");
            try
            {
                var screen = on.AddComponent<HeadshotLockOnScreen>();
                var colours = new HeadshotLockOnColours();
                foreach (var (language, want) in new[] { ("de-AT", "Dein Gesicht wird gesucht"), ("pt_BR", "Procurando seu rosto"), ("zh-TW", "正在尋找你的臉"), ("zh-Hans", "正在寻找你的脸"), ("xx", "Looking for your face") })
                {
                    screen.Clear();
                    screen.Step(0.5f, true, 0, false, new HeadshotLockOnText(), colours, language);
                    Assert.AreEqual(want, screen.Title, language);
                }
                screen.Clear();
                screen.Step(0.5f, true, 0, false, new HeadshotLockOnText { looking = "Wo bist du?" }, colours, "de");
                Assert.AreEqual(("Wo bist du?", "Achte darauf, dass die Kamera dich sehen kann."), (screen.Title, screen.More));
            }
            finally
            {
                UnityEngine.Object.DestroyImmediate(on);
            }
        }

        [Test]
        public void TheLockOnScreenSaysWhatToDoAndGoesOnceLockedOn()
        {
            var on = new GameObject("lock");
            try
            {
                var screen = on.AddComponent<HeadshotLockOnScreen>();
                var text = new HeadshotLockOnText { hint = "Or press R." };
                var colours = new HeadshotLockOnColours();
                screen.Step(0.3f, true, 0, false, text, colours, "en-GB");
                Assert.IsFalse(screen.Shown, "a lock waited for a moment is not shown");
                screen.Step(0.3f, true, 0, false, text, colours, "en-GB");
                Assert.AreEqual((true, "Looking for your face"), (screen.Shown, screen.Title));
                screen.Step(0.1f, true, 0.4f, true, text, colours, "en-GB");
                Assert.AreEqual(("Hold still and look at the dot", "", 0.4f), (screen.Title, screen.More, screen.Near));
                screen.Step(0.4f, true, 0.4f, false, text, colours, "en-GB");
                Assert.AreEqual("Hold still and look at the dot", screen.Title, "a flicker of the head changes no words");
                screen.Step(0.2f, true, 0, false, text, colours, "en-GB");
                Assert.AreEqual("Looking for your face", screen.Title, "a head gone does");
                screen.Step(6.1f, true, 0.2f, true, text, colours, "en-GB");
                Assert.AreEqual("Or press R.", screen.More);
                screen.Step(0.1f, false, 1, true, text, colours, "en-GB");
                Assert.AreEqual((true, true, "Tracking"), (screen.Shown, screen.Locked, screen.Title));
                screen.Step(0.7f, false, 1, true, text, colours, "en-GB");
                screen.Step(0.1f, false, 1, true, text, colours, "en-GB");
                Assert.AreEqual((false, false), (screen.Shown, screen.enabled), "and gone");
                screen.Step(0.1f, false, 1, true, text, colours, "en-GB");
                Assert.IsFalse(screen.Shown, "a tracker with a centre shows nothing");
            }
            finally
            {
                UnityEngine.Object.DestroyImmediate(on);
            }
        }

        [Test]
        public void FramesPushedInGiveWhatTheTrackerProgramGave()
        {
            const int gapMs = 230, frameCount = 89;
            string clipPath = Environment.GetEnvironmentVariable("HEADSHOT_REPLAY_HCR");
            Assert.IsNotNull(clipPath, "HEADSHOT_REPLAY_HCR names the golden's clip (a .hcr from tools/record_hcr.py)");
            var frames = new List<(bool tracking, string centre, bool kept, HeadshotPose? pose)>();
            int refused = 0;
            // (The tracker program's golden was made with the camera's tilt unmeasured.)
            using (var session = HeadshotSession.Open(cameraTilt: HeadshotSession.CameraTiltOff))
            {
                // A response set and taken back: the poses below are one to one with the head, as the golden's.
                session.SetResponse(HeadshotAxis.Yaw, 2, new[] { new Vector2(30, 90) }, new[] { new Vector2(20, 40) });
                session.SetResponse(HeadshotAxis.Yaw, 1);
                session.SetResponsePreset("cockpit");
                session.SetResponsePreset("even");
                session.SetOpenTrackResponse(true);
                Assert.Throws<HeadshotException>(() => session.SetResponsePreset("nope"));
                Assert.Throws<HeadshotException>(() => session.SetResponse(HeadshotAxis.Yaw, 9));
                WaitFor(session, HeadshotEventType.Ready, 60000);
                Assert.AreEqual(HeadshotState.Ready, session.Poll().State);
                session.SetSmoothing("off", 0, 0, 0);
                using (var clip = new BinaryReader(File.OpenRead(clipPath)))
                {
                    int Int() { var b = clip.ReadBytes(4); Array.Reverse(b); return BitConverter.ToInt32(b, 0); }
                    Assert.AreEqual(0x48435231, Int(), "a .hcr clip");
                    Int();
                    int w = Int(), h = Int();
                    var began = DateTime.UtcNow;
                    long t0 = HeadshotSession.NowNs();
                    string keptFirst = null;
                    bool centred = false;
                    for (int i = 0; i < frameCount; i++)
                    {
                        clip.ReadBytes(16);
                        var luma = clip.ReadBytes(w * h);
                        int wait = (int)(began.AddMilliseconds(gapMs * i) - DateTime.UtcNow).TotalMilliseconds;
                        if (wait > 0) Thread.Sleep(wait);
                        ulong readBefore = session.Poll().FramesRead;
                        session.PushFrame(luma, w, w, h, t0 + (long)gapMs * 1000000 * i);
                        var until = DateTime.UtcNow.AddSeconds(10);
                        var p = session.Poll();
                        while (p.FramesRead == readBefore && DateTime.UtcNow < until)
                        {
                            Thread.Sleep(2);
                            p = session.Poll();
                        }
                        string centre = null;
                        bool kept = false;
                        while (session.TryNextEvent(out var e))
                        {
                            switch (e.Type)
                            {
                                case HeadshotEventType.CentreTaken:
                                    centre = "taken";
                                    kept = true;
                                    keptFirst = keptFirst ?? session.Kept();
                                    break;
                                case HeadshotEventType.CentreMissed: centre = "missed"; break;
                                case HeadshotEventType.CentreRefused: refused++; break;
                                default: Assert.Fail($"an event the test does not expect: {e.Type} {e.Message}"); break;
                            }
                        }
                        if (p.FramesRead == readBefore) continue;
                        centred |= centre == "taken";
                        Assert.AreEqual(centred, p.LockOn == 1f, $"frame {frames.Count}: LockOn {p.LockOn}");
                        frames.Add((p.Tracking, centre, kept, p.HasPose ? p.Pose : (HeadshotPose?)null));
                        switch (frames.Count)
                        {
                            case 10: case 45: session.Recenter(); break;
                            case 35: session.SetFov(62); centred = false; break;
                            case 55: session.SetCentre(keptFirst); break;
                        }
                    }
                }
                Thread.Sleep(300);
                while (session.TryNextEvent(out var e)) refused += e.Type == HeadshotEventType.CentreRefused ? 1 : 0;
            }
            Assert.AreEqual(1, refused, "the kept centre at the wrong field of view");

            var want = (List<object>)((Dictionary<string, object>)Json.Parse(File.ReadAllText(GoldenPath())))["frames"];
            Assert.AreEqual(want.Count, frames.Count, "frames read");
            for (int i = 0; i < want.Count; i++)
            {
                var w = (Dictionary<string, object>)want[i];
                var g = frames[i];
                string where = $"frame {i}";
                Assert.AreEqual(w["tracking"], g.tracking, where);
                Assert.AreEqual(w["centre"], g.centre, where);
                Assert.AreEqual(w["kept"], g.kept, where);
                Assert.AreEqual(w["pose"] == null, g.pose == null, where);
                if (g.pose is HeadshotPose q)
                {
                    var wp = (Dictionary<string, object>)w["pose"];
                    double R(double v) => Math.Round(v * 1000) / 1000;
                    var got = new Dictionary<string, double> { ["x"] = q.X, ["y"] = q.Y, ["z"] = q.Z, ["yaw"] = q.Yaw, ["pitch"] = q.Pitch, ["roll"] = q.Roll };
                    foreach (var kv in got) Assert.That(Math.Abs(R(kv.Value) - (double)wp[kv.Key]), Is.LessThanOrEqualTo(0.002), $"{where} {kv.Key}");
                    Assert.AreEqual(wp["recentered"], q.Recentered, where);
                }
            }
        }

        [UnityTest]
        public IEnumerator ATrackerLoadsWithTrackingOffAndLeavesItsPivotWhereItStood()
        {
            yield return new EnterPlayMode();
            var rig = new GameObject("Rig");
            var pivot = new GameObject("Pivot").transform;
            pivot.SetParent(rig.transform, false);
            pivot.localPosition = new Vector3(1, 2, 3);
            var tracker = rig.AddComponent<HeadshotTracker>();
            tracker.pivot = pivot;
            var until = DateTime.UtcNow.AddSeconds(60);
            while (tracker.Status != HeadshotTrackerStatus.Off && DateTime.UtcNow < until) yield return null;
            Assert.AreEqual(HeadshotTrackerStatus.Off, tracker.Status, tracker.StatusMessage);
            yield return null;
            Assert.AreEqual(new Vector3(1, 2, 3), pivot.localPosition, "nothing moves with tracking off");
            Assert.AreEqual(Quaternion.identity, pivot.localRotation);
            yield return new ExitPlayMode();
        }

        [UnityTest]
        public IEnumerator ATrackerHandsOnTheCentreLevelledByTheTiltItMeasuresAsACentreTaken()
        {
            yield return new EnterPlayMode();
            // (Read after entering play mode, whose domain reload loses the locals set before it.)
            string clipPath = Environment.GetEnvironmentVariable("HEADSHOT_REPLAY_HCR");
            Assert.IsNotNull(clipPath, "HEADSHOT_REPLAY_HCR names the golden's clip (a .hcr from tools/record_hcr.py)");
            var rig = new GameObject("Rig");
            var tracker = rig.AddComponent<HeadshotTracker>();
            tracker.pivot = new GameObject("Pivot").transform;
            var centres = new List<string>();
            tracker.CentreTaken += centres.Add;
            var until = DateTime.UtcNow.AddSeconds(60);
            while (tracker.Status != HeadshotTrackerStatus.Off && DateTime.UtcNow < until) yield return null;
            Assert.AreEqual(HeadshotTrackerStatus.Off, tracker.Status, tracker.StatusMessage);
            string modelsDir = Path.Combine(Application.persistentDataPath, "headshot", "models-" + HeadshotSession.Version());
            Assert.IsTrue(File.Exists(Path.Combine(modelsDir, "headshot", "LICENSE")), "the Headshot Model Licence copied out beside the models");
            Assert.IsTrue(File.Exists(Path.Combine(modelsDir, "geocalib", "LICENSE")), "GeoCalib's licence copied out beside its net");
            using (var clip = new BinaryReader(File.OpenRead(clipPath)))
            {
                int Int() { var b = clip.ReadBytes(4); Array.Reverse(b); return BitConverter.ToInt32(b, 0); }
                Assert.AreEqual(0x48435231, Int(), "a .hcr clip");
                int count = Int();
                int w = Int(), h = Int();
                long frames = clip.BaseStream.Position;
                // (The clip again from its start once it ends: the tilt is measured behind every other
                // thread, which on a busy machine has taken over a minute. The test framework stops a test at three.)
                for (int i = 0; i < 1500 && (centres.Count == 0 || !centres[centres.Count - 1].StartsWith("{\"version\":4,")); i++)
                {
                    if (i % count == 0) clip.BaseStream.Position = frames;
                    clip.ReadBytes(16);
                    tracker.Session.PushFrame(clip.ReadBytes(w * h), w, w, h, HeadshotSession.NowNs());
                    if (i == 10) tracker.Recenter();
                    var next = DateTime.UtcNow.AddMilliseconds(100);
                    while (DateTime.UtcNow < next) yield return null;
                }
            }
            Assert.GreaterOrEqual(centres.Count, 2, "a centre taken, then levelled: " + string.Join(" ", centres));
            StringAssert.StartsWith("{\"version\":3,", centres[0]);
            StringAssert.StartsWith("{\"version\":4,", centres[centres.Count - 1]);
            yield return new ExitPlayMode();
        }

        [UnityTest]
        public IEnumerator ASessionLeftOpenInPlayModeIsFreedWhenPlayModeEnds()
        {
            yield return new EnterPlayMode();
            // (Opened and never disposed, as a game script might leave one.)
            HeadshotSession.Open();
            yield return new ExitPlayMode();
            // (One still open would refuse this one as busy.)
            using (var next = HeadshotSession.Open())
                Assert.IsTrue(next.IsOpen);
        }
    }

    /// <summary>Enough JSON for the golden: objects, arrays, strings without escapes beyond \", numbers, true,
    /// false and null.</summary>
    static class Json
    {
        public static object Parse(string s)
        {
            int i = 0;
            var v = Value(s, ref i);
            return v;
        }

        static void Space(string s, ref int i) { while (i < s.Length && char.IsWhiteSpace(s[i])) i++; }

        static object Value(string s, ref int i)
        {
            Space(s, ref i);
            switch (s[i])
            {
                case '{':
                    var o = new Dictionary<string, object>();
                    i++;
                    for (Space(s, ref i); s[i] != '}'; Space(s, ref i))
                    {
                        var key = (string)Value(s, ref i);
                        Space(s, ref i);
                        i++; // :
                        o[key] = Value(s, ref i);
                        Space(s, ref i);
                        if (s[i] == ',') i++;
                    }
                    i++;
                    return o;
                case '[':
                    var a = new List<object>();
                    i++;
                    for (Space(s, ref i); s[i] != ']'; Space(s, ref i))
                    {
                        a.Add(Value(s, ref i));
                        Space(s, ref i);
                        if (s[i] == ',') i++;
                    }
                    i++;
                    return a;
                case '"':
                    var b = new StringBuilder();
                    for (i++; s[i] != '"'; i++) b.Append(s[i] == '\\' ? s[++i] : s[i]);
                    i++;
                    return b.ToString();
                default:
                    if (s.Substring(i).StartsWith("true")) { i += 4; return true; }
                    if (s.Substring(i).StartsWith("false")) { i += 5; return false; }
                    if (s.Substring(i).StartsWith("null")) { i += 4; return null; }
                    int start = i;
                    while (i < s.Length && "+-0123456789.eE".IndexOf(s[i]) >= 0) i++;
                    return double.Parse(s.Substring(start, i - start), CultureInfo.InvariantCulture);
            }
        }
    }
}
