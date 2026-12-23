// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The package's demo: put this on an empty object in an empty scene and press Play. It builds a
// camera rig with a pivot for the head, a few boxes to look past, and a HeadshotTracker. T turns
// tracking on and off; R or the pad's button 6 (Unity's JoystickButton6) recenters. A game binds
// these in its own input instead. The keys are read through the old Input Manager, so they need Active
// Input Handling set to Input Manager (Old) or Both.

using Itsloopyo.Headshot;
using UnityEngine;

public class HeadshotDemo : MonoBehaviour
{
    HeadshotTracker tracker;
    string status = "";
    string note = "";

    void Start()
    {
        var rig = new GameObject("Camera rig").transform;
        rig.position = new Vector3(0, 0, -2);
        var pivot = new GameObject("Head pivot").transform;
        pivot.SetParent(rig, false);
        var view = Camera.main != null ? Camera.main : new GameObject("Camera").AddComponent<Camera>();
        view.transform.SetParent(pivot, false);
        view.transform.localPosition = Vector3.zero;
        view.transform.localRotation = Quaternion.identity;

        foreach (var at in new[] { new Vector3(-0.6f, 0, -0.6f), Vector3.zero, new Vector3(0.8f, 0, 1.5f) })
        {
            var box = GameObject.CreatePrimitive(PrimitiveType.Cube);
            box.transform.position = at;
            box.transform.localScale = Vector3.one * 0.4f;
        }

        tracker = rig.gameObject.AddComponent<HeadshotTracker>();
        tracker.pivot = pivot;
#if ENABLE_LEGACY_INPUT_MANAGER
        tracker.lockOnText.hint = "Or press R to lock on now.";
#endif
        // (Adding it started it: the status it is in already is shown first.)
        Show(tracker.Status, tracker.StatusMessage);
        tracker.StatusChanged += Show;
        tracker.RecenterExternal += message => note = message;
        tracker.SourceChanged += (_, _) => note = "";
    }

    void Show(HeadshotTrackerStatus s, string message) => status = message == "" ? s.ToString() : $"{s}: {message}";

#if ENABLE_LEGACY_INPUT_MANAGER
    const string Keys = "T turns it on and off, R recenters.";
#else
    const string Keys = "its keys need Active Input Handling set to Input Manager (Old) or Both.";
#endif

    void Update()
    {
#if ENABLE_LEGACY_INPUT_MANAGER
        if (Input.GetKeyDown(KeyCode.T))
        {
            if (tracker.trackingOn) tracker.TurnOff();
            else tracker.TurnOn();
        }
        if (Input.GetKeyDown(KeyCode.R) || Input.GetKeyDown(KeyCode.JoystickButton6)) tracker.Recenter();
#endif
    }

    void OnGUI()
    {
        GUI.Label(new Rect(16, 16, 900, 24), $"Head tracking: {status}. {Keys}");
        if (note != "") GUI.Label(new Rect(16, 40, 900, 24), note);
    }
}
