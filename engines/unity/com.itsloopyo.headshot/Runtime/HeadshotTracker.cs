// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

using System;
using System.Collections.Generic;
using System.Globalization;
using UnityEngine;

[assembly: System.Runtime.CompilerServices.InternalsVisibleTo("Itsloopyo.Headshot.Tests.Editor")]

namespace Itsloopyo.Headshot
{
    public enum HeadshotTrackerStatus
    {
        /// <summary>The library does not load here, or an XR headset drives the view; the message says which.</summary>
        Unavailable,
        /// <summary>The nets are loading.</summary>
        Loading,
        /// <summary>Loaded, the camera closed.</summary>
        Off,
        /// <summary>The camera is being opened (the player may be looking at the system's question).</summary>
        Starting,
        /// <summary>The camera is open and no head is followed.</summary>
        NoFace,
        Tracking,
        /// <summary>The camera did not open or stopped; the message says why (denied, in use, unplugged). Stays until
        /// the next <see cref="HeadshotTracker.TurnOn"/> or <see cref="HeadshotTracker.TurnOff"/>.</summary>
        CameraLost,
        /// <summary>The tracker failed and stopped; the message says why.</summary>
        Failed,
    }

    /// <summary>Head tracking from the player's webcam. Put it on any object and point <see cref="pivot"/> at a
    /// transform between the camera rig and the camera, which the game does not move itself: the head turns and
    /// moves the pivot from where it stood, each frame set, never added to. Off until <see cref="TurnOn"/>.
    /// The first time, the tracker locks on: the player looks at the screen and keeps still for a second and a half, and
    /// the view stays where it stood until then, with a screen that says so (<see cref="lockOnScreen"/>).
    /// A failure of any kind is a <see cref="Status"/> or a log line, never an exception, and the game runs on.
    /// An XR headset that drives the view makes it <see cref="HeadshotTrackerStatus.Unavailable"/>, checked each frame.
    /// While tracking is on it also listens for OpenTrack on UDP <see cref="OpenTrackPort"/>: from a sender's first
    /// packet it follows the sender and lets the webcam go, and one second after the last packet it opens the webcam
    /// again.</summary>
    [AddComponentMenu("Headshot/Headshot Tracker")]
    public sealed class HeadshotTracker : MonoBehaviour
    {
        // How quickly the view goes back to where it stood once no head is followed, per second.
        const float SettlePerSecond = 3f;
        // The library's own, which a new session listens on.
        const int DefaultOpenTrackPort = 4242;

        [Tooltip("The transform the head turns and moves, starting from where it was when the tracker first moved it.")]
        public Transform pivot;
        [Tooltip("Open the camera when enabled. Off: the nets load ahead and the camera opens on TurnOn.")]
        public bool trackingOn;
        /// <summary>The camera to open, by its id from <see cref="ListCameras"/>; empty to take (on Windows) the first that gives a
        /// picture, a real camera, or a virtual one (NDI's, say) only when there is no real camera; elsewhere the system default. A change takes effect at the next <see cref="TurnOn"/>.</summary>
        [Tooltip("The camera to open, by its id; empty for the first that gives a picture (on Windows; elsewhere the system default). Takes effect at the next TurnOn.")]
        public string cameraId = "";
        [Tooltip("The camera's diagonal field of view in degrees, or 0 to find it: the one the camera's maker lists, for a camera the tracker knows, or else one measured with the camera's tilt a few seconds after it opens.")]
        [Range(0, 179)] [SerializeField] float fovDeg = 0;
        [Tooltip("The UDP port to listen on for OpenTrack while tracking is on; 0 for none.")]
        [Range(0, 65535)] [SerializeField] int opentrackPort = DefaultOpenTrackPort;
        [Tooltip("Listen for OpenTrack on this machine only (127.0.0.1), so a sender on another machine is not heard. Off: a phone on the network can send.")]
        [SerializeField] bool opentrackLocalOnly;
        [Tooltip("Shape an OpenTrack sender's poses by the response (SetResponse, SetResponsePreset) too. Off: they are used as sent, since OpenTrack has curves of its own.")]
        [SerializeField] bool opentrackResponse;
        [Tooltip("Measure the camera's tilt from its first frames and again at each recenter and level the centre by it, so leaning toward the screen moves the view forward even if the head was tipped up or down when it was centred. (Turning the head turns the view about the vertical with this on or off.) Read when the tracker is enabled.")]
        public bool cameraTilt = true;
        [Tooltip("Save each camera's centre in PlayerPrefs and restore it the next time that camera opens.")]
        public bool keepCentre = true;
        /// <summary>Shows the package's lock-on screen over the game while the tracker locks on. Off: draw your own from
        /// <see cref="LockingOn"/>, <see cref="LockOn"/> and <see cref="Status"/>.</summary>
        [Tooltip("Show the lock-on screen over the game while the tracker waits for the player to look at the screen and keep still.")]
        public bool lockOnScreen = true;
        [Tooltip("The lock-on screen's words.")]
        public HeadshotLockOnText lockOnText = new HeadshotLockOnText();
        /// <summary>The language of the lock-on screen's own words, as a tag such as "de" or "pt-BR", for a game with a
        /// language setting of its own. Empty: the system's (Application.systemLanguage). The package has words for en, de,
        /// es, fr, it, ja, ko, nl, pl, pt (Brazilian), ru, tr, uk, zh-Hans and zh-Hant, and uses English for any other.</summary>
        [Tooltip("The language of the lock-on screen's own words, as a tag such as \"de\" or \"pt-BR\". Empty: the system's.")]
        public string lockOnLanguage = "";
        [Tooltip("The lock-on screen's colours.")]
        public HeadshotLockOnColours lockOnColours = new HeadshotLockOnColours();
        /// <summary>The crosshair, or any UI element on a Screen Space canvas that marks where the player aims. The head
        /// turns the view and not the aim, so a crosshair fixed to the middle of the screen marks where the head looks.
        /// While the head moves the view, the element's pivot is put each frame on where the aim falls in the picture:
        /// the first thing a ray from the camera, as it would stand without the head, hits within
        /// <see cref="reticleRange"/> (else the end of that ray). It is hidden while that point is behind the view. Once
        /// the view is back where it stood, the element goes back to where it was, and is shown again if it was hidden
        /// here; until the head moves the view it is left alone.</summary>
        [Tooltip("The crosshair, on a Screen Space canvas: while the head moves the view, its pivot is put each frame where the aim falls in the picture. Hidden while that point is behind the view, and put back where it was once the view is back too.")]
        public RectTransform reticle;
        /// <summary>How far the aim is followed for something it hits, in metres.</summary>
        [Tooltip("How far the aim is followed for something it hits, in metres.")]
        public float reticleRange = 1000;
        /// <summary>The layers the aim's ray hits; every layer but Ignore Raycast by default. Triggers are not hit, nor
        /// the player's own colliders: those on the nearest object at or above the camera with a Rigidbody or a
        /// CharacterController, and on everything under it.</summary>
        [Tooltip("The layers the aim's ray hits. Triggers are not hit, nor the colliders under the nearest Rigidbody or CharacterController at or above the camera.")]
        public LayerMask reticleLayers = Physics.DefaultRaycastLayers;

        public HeadshotTrackerStatus Status { get; private set; } = HeadshotTrackerStatus.Off;
        public string StatusMessage { get; private set; } = "";
        /// <summary>The status changed; the message says why where there is a why.</summary>
        public event Action<HeadshotTrackerStatus, string> StatusChanged;
        /// <summary>A centre was taken (by <see cref="Recenter"/>, or by the tracker once the head settles), or levelled
        /// by the camera's measured tilt. With <see cref="keepCentre"/> the tracker keeps it itself; a game that keeps
        /// its own gives it back with <see cref="SetCentre"/>.</summary>
        public event Action<string> CentreTaken;
        /// <summary>A recenter found no head within a quarter of a second.</summary>
        public event Action CentreMissed;
        /// <summary>A <see cref="Recenter"/> was asked while an OpenTrack sender is followed, and nothing was done: the
        /// sender is recentred in the sender. The message is words to show the player.</summary>
        public event Action<string> RecenterExternal;
        /// <summary>Where the poses come from now.</summary>
        public HeadshotSource Source { get; private set; } = HeadshotSource.Webcam;
        /// <summary>The poses come from elsewhere now; the message says why. Raised too when <see cref="TurnOff"/>
        /// takes it back to the webcam.</summary>
        public event Action<HeadshotSource, string> SourceChanged;
        /// <summary>The cameras <see cref="ListCameras"/> asked for, real cameras ahead of virtual ones; empty with why
        /// when they could not be listed.</summary>
        public event Action<List<HeadshotCamera>, string> CamerasListed;

        /// <summary>How near the tracker is to its first centre: 0 with no head or one moving, up towards 1 while the head
        /// keeps still, and exactly 1 once there is a centre, taken or kept. 1 too while an OpenTrack sender is
        /// followed.</summary>
        public float LockOn { get; private set; }
        /// <summary>The webcam is being read and there is no centre yet: the view stays where it stood until the player
        /// looks at the screen and keeps still for a second and a half. A good time for a game to pause. False again once
        /// no head has been seen for 10 seconds, so a covered camera does not keep the game waiting, until one is.</summary>
        public bool LockingOn { get; private set; }

        /// <summary>The pose drawn this frame, when <see cref="HasPose"/>.</summary>
        public HeadshotPose Pose { get; private set; }
        /// <summary>A head is followed, and the tracker has locked on.</summary>
        public bool HasPose { get; private set; }
        /// <summary>The tracker's session, for what this component does not cover; null while unavailable or failed.</summary>
        public HeadshotSession Session => session;

        /// <summary>The camera's diagonal field of view in degrees, under 180, or 0 (the default) to find it, from code or the
        /// inspector. A new centre is taken unless the camera is
        /// already read at that field of view. One out of range is refused with a warning.</summary>
        public float FovDeg
        {
            get => fovDeg;
            set
            {
                if (!(value >= 0f && value < 180f))
                {
                    Debug.LogWarning($"Headshot: a field of view of {value} degrees was refused: it must be 0 or over, and under 180");
                    return;
                }
                fovDeg = value;
            }
        }

        /// <summary>The UDP port OpenTrack poses are listened for on while tracking is on, from code or the inspector;
        /// 0 for none. 4242 by default.</summary>
        public int OpenTrackPort
        {
            get => opentrackPort;
            set => opentrackPort = value;
        }

        /// <summary>Listen for OpenTrack on this machine alone (127.0.0.1), from code or the inspector, so a sender
        /// on another machine is not heard. False by default: a phone on the network can send.</summary>
        public bool OpenTrackLocalOnly
        {
            get => opentrackLocalOnly;
            set => opentrackLocalOnly = value;
        }

        /// <summary>Shape an OpenTrack sender's poses by the response (<see cref="SetResponse"/>,
        /// <see cref="SetResponsePreset"/>) too, from code or the inspector. False by default: OpenTrack has curves of its
        /// own, and with both the one is on top of the other.</summary>
        public bool OpenTrackResponse
        {
            get => opentrackResponse;
            set => opentrackResponse = value;
        }

        HeadshotSession session;
        HeadshotLockOnScreen lockScreen;
        // The frames read when the camera opened: no lock is waited for before its first.
        ulong framesAtStart;
        // A lock is not waited for once no head has been seen for this long, until one is: the camera may be covered.
        const float NoHeadSeconds = 10f;
        float noHeadFor;
        // (The pivot's own transform, taken the first frame the tracker sets it, so it may be given after the
        // component is added.)
        Transform rested;
        Vector3 restPosition;
        Quaternion restRotation;
        internal Vector3 shownPosition;
        internal Quaternion shownRotation = Quaternion.identity;
        // How far along the aim its point is: to what the ray hit.
        internal float aimDistance;
        // The reticle while the head moves the view, and where it stood before.
        RectTransform takenReticle;
        Vector3 takenPosition;
        // It was hidden here, for the aim being behind the view; only this shows it again.
        bool reticleHidden;
        RectTransform warnedReticle;
        // The head moves the view this frame; and the aim's ray has been cast since it last did, giving aimDistance.
        bool viewMoved;
        bool aimTraced;
        string openCamera;
        // The field of view the session runs at, which the centres are kept under.
        float sessionFov;
        int sessionPort;
        bool sessionLocalOnly;
        bool sessionResponse;

        /// <summary>The pose on Unity's axes: OpenTrack's pitch and surge come the other way, and its sway too, as
        /// the npm package's README maps them for three.js, which is right-handed where Unity is left.</summary>
        public static void ToUnity(in HeadshotPose p, out Vector3 position, out Quaternion rotation)
        {
            rotation = Quaternion.Euler(-(float)p.Pitch, (float)p.Yaw, (float)p.Roll);
            position = new Vector3(-(float)p.X, (float)p.Y, -(float)p.Z) / 100f;
        }

        // (Not XRSettings.isDeviceActive: that is in the VR module up to Unity 6000.4, which a project with XR Plugin
        // Management 4.5.3 or later need not have, and in the XR module from 6000.5, where the VR module is gone.)
        static readonly List<UnityEngine.XR.XRDisplaySubsystem> displays = new List<UnityEngine.XR.XRDisplaySubsystem>();

        static bool XrDrivesView()
        {
            SubsystemManager.GetSubsystems(displays);
            foreach (var display in displays)
                if (display.running) return true;
            return false;
        }

        void OnEnable()
        {
            if (XrDrivesView())
            {
                Unavailable("an XR headset drives the view");
                return;
            }
            if (!HeadshotSession.Available(out var why))
            {
                Unavailable(why);
                return;
            }
            try
            {
                session = HeadshotSession.Open(fovDeg: fovDeg, cameraTilt: cameraTilt ? HeadshotSession.CameraTiltOn : HeadshotSession.CameraTiltOff);
                sessionFov = fovDeg;
                sessionPort = DefaultOpenTrackPort;
                sessionLocalOnly = false;
                sessionResponse = false;
            }
            catch (Exception e) when (e is HeadshotException || e is System.IO.IOException || e is UnauthorizedAccessException)
            {
                Unavailable(e.Message);
                return;
            }
            if (opentrackPort != sessionPort) ApplyOpenTrackPort();
            if (opentrackLocalOnly != sessionLocalOnly) ApplyOpenTrackLocalOnly();
            if (opentrackResponse != sessionResponse) ApplyOpenTrackResponse();
            Set(HeadshotTrackerStatus.Loading, "");
            if (trackingOn) Ask(() => session.Start(cameraId), true);
        }

        void OnDestroy()
        {
            if (lockScreen != null) Destroy(lockScreen);
        }

        void OnDisable()
        {
            Close();
            if (Status != HeadshotTrackerStatus.Unavailable && Status != HeadshotTrackerStatus.Failed) Set(HeadshotTrackerStatus.Off, "");
        }

        /// <summary>Where the aim falls in the picture this frame, in the pixels of the camera under <see cref="pivot"/>
        /// from the bottom left, as <see cref="Camera.WorldToScreenPoint(Vector3)"/> gives them (the screen's, unless the
        /// camera draws to a texture), for a crosshair the game draws itself. OnGUI's y runs down from the top: with
        /// GUI.matrix left as it is, draw it at <c>Screen.height - y</c>. <see cref="reticle"/> does this for a UI
        /// element. The point is worked out as <see cref="reticle"/>'s is: the first thing hit along the aim, as the camera
        /// would stand without the head, within <see cref="reticleRange"/>. While the head does not move the view, or with no
        /// <see cref="pivot"/>, it is the middle of the picture of the camera under the pivot (of the screen with none),
        /// and no ray is cast. False while the aim's point is behind the view: hide the crosshair then. Ask after the
        /// tracker's LateUpdate, from OnGUI or a later LateUpdate.</summary>
        public bool TryGetAimScreenPoint(out Vector2 screenPoint)
        {
            var camera = pivot != null ? pivot.GetComponentInChildren<Camera>() : null;
            // (A pivot given since the last LateUpdate has not been moved yet.)
            if (!viewMoved || camera == null || rested != pivot)
            {
                screenPoint = camera != null ? camera.pixelRect.center : new Vector2(Screen.width, Screen.height) / 2;
                return true;
            }
            var screen = AimScreen(camera);
            screenPoint = screen;
            return screen.z > 0;
        }

        /// <summary>Opens the camera and follows the head.</summary>
        public void TurnOn()
        {
            trackingOn = true;
            if (!SessionLive()) return;
            if (Status == HeadshotTrackerStatus.CameraLost) Set(HeadshotTrackerStatus.Starting, "");
            Ask(() => session.Start(cameraId), true);
        }

        /// <summary>Closes the camera; the nets stay loaded.</summary>
        public void TurnOff()
        {
            trackingOn = false;
            if (!SessionLive()) return;
            if (Status == HeadshotTrackerStatus.CameraLost) Set(HeadshotTrackerStatus.Off, "");
            Ask(() => session.Stop(), true);
            // (The library gives no source event for a stop: it lets an OpenTrack sender go with tracking.)
            SetSource(HeadshotSource.Webcam, "tracking was turned off");
        }

        /// <summary>Asks for the cameras there are; <see cref="CamerasListed"/> gives them, for a setting the player
        /// picks <see cref="cameraId"/> from.</summary>
        public void ListCameras()
        {
            if (SessionLive()) Ask(() => session.ListCameras(), false);
            else CamerasListed?.Invoke(new List<HeadshotCamera>(), StatusMessage != "" ? StatusMessage : "the tracker is not loaded");
        }

        /// <summary>Makes where the head is now the centre. Bind it to an action in the game's input. While an OpenTrack
        /// sender is followed it does nothing and raises <see cref="RecenterExternal"/>.</summary>
        public void Recenter()
        {
            if (SessionLive()) Ask(() => session.Recenter(), false);
        }

        /// <summary>A centre from <see cref="CentreTaken"/> in an earlier session. One taken at another field of view or
        /// by an older version is refused, which is normal: the next centre taken replaces it.</summary>
        public void SetCentre(string kept)
        {
            if (SessionLive()) Ask(() => session.SetCentre(kept), false);
        }

        /// <summary>The smoothing: "off", "accela", "one-euro", "steady" or "headlock", amount from 0 to 1.</summary>
        public void SetSmoothing(string filter, float amount)
        {
            if (SessionLive()) Ask(() => session.SetSmoothing(filter, amount), false);
        }

        /// <summary>How far one axis goes in the game for how far the head went, as
        /// <see cref="HeadshotSession.SetResponse"/> takes it. For the webcam's poses, and an OpenTrack sender's too with
        /// <see cref="OpenTrackResponse"/>.</summary>
        public void SetResponse(HeadshotAxis axis, float sensitivity, Vector2[] pos = null, Vector2[] neg = null)
        {
            if (SessionLive()) Ask(() => session.SetResponse(axis, sensitivity, pos, neg), false);
        }

        /// <summary>The curves of all six axes at once: "even" (one to one), "cockpit" or "look-behind". The
        /// sensitivities stay.</summary>
        public void SetResponsePreset(string preset)
        {
            if (SessionLive()) Ask(() => session.SetResponsePreset(preset), false);
        }

        // A call into the session: one the state does not take (a stop with the camera closed) is nothing; a start or
        // stop that fails loses the camera; anything else says why in the log.
        void Ask(Action call, bool camera)
        {
            try
            {
                call();
            }
            catch (HeadshotException e) when (e.Code == HeadshotSession.ErrState)
            {
            }
            catch (HeadshotException e)
            {
                Debug.LogWarning("Headshot: " + e.Message);
                if (camera) Set(HeadshotTrackerStatus.CameraLost, e.Message);
            }
        }

        void Update()
        {
            if (!SessionLive()) return;
            if (XrDrivesView())
            {
                Close();
                Unavailable("an XR headset drives the view");
                return;
            }
            if (fovDeg != sessionFov)
            {
                float asked = fovDeg;
                bool taken = false;
                Ask(() => { session.SetFov(asked); taken = true; }, false);
                if (taken) sessionFov = asked;
                else fovDeg = sessionFov;
            }
            if (opentrackPort != sessionPort) ApplyOpenTrackPort();
            if (opentrackLocalOnly != sessionLocalOnly) ApplyOpenTrackLocalOnly();
            if (opentrackResponse != sessionResponse) ApplyOpenTrackResponse();
            // (A handler of the events below may disable this component, which closes the session.)
            while (SessionLive() && session.TryNextEvent(out var e))
            {
                switch (e.Type)
                {
                    case HeadshotEventType.Started:
                        // (The camera may be closed again already, by a stop asked as it opened.)
                        openCamera = null;
                        Ask(() => openCamera = session.Camera().Id, false);
                        framesAtStart = session.Poll().FramesRead;
                        if (keepCentre && openCamera != null && PlayerPrefs.HasKey(CentreKey()))
                            Ask(() => session.SetCentre(PlayerPrefs.GetString(CentreKey())), false);
                        break;
                    case HeadshotEventType.StartFailed:
                    case HeadshotEventType.Ended:
                        // (With tracking turned off since, this is the camera closing as asked: a stop that caught
                        // a start before it opened gives "closed before it was opened".)
                        if (!trackingOn) break;
                        Set(HeadshotTrackerStatus.CameraLost, e.Message);
                        Debug.LogWarning("Headshot: " + e.Message);
                        break;
                    case HeadshotEventType.CentreTaken:
                    case HeadshotEventType.CentreLevelled:
                        string kept = null;
                        Ask(() => kept = session.Kept(), false);
                        if (kept == null) break;
                        if (keepCentre && openCamera != null)
                        {
                            PlayerPrefs.SetString(CentreKey(), kept);
                            PlayerPrefs.Save();
                        }
                        CentreTaken?.Invoke(kept);
                        break;
                    case HeadshotEventType.CentreMissed:
                        CentreMissed?.Invoke();
                        break;
                    case HeadshotEventType.RecenterExternal:
                        RecenterExternal?.Invoke(e.Message);
                        break;
                    case HeadshotEventType.Cameras:
                        var cameras = new List<HeadshotCamera>();
                        string why = e.Message;
                        if (why == "")
                        {
                            try { cameras = session.Cameras(); }
                            catch (HeadshotException x) { why = x.Message; }
                        }
                        if (why != "") Debug.LogWarning("Headshot: the cameras could not be listed: " + why);
                        CamerasListed?.Invoke(cameras, why);
                        break;
                    case HeadshotEventType.Source:
                        // (One queued before a TurnOff: tracking is off now, and the source back to the webcam.)
                        if (!trackingOn) break;
                        Debug.Log("Headshot: " + e.Message);
                        // (The webcam opens again some time after it is the source again.)
                        framesAtStart = session.Poll().FramesRead;
                        SetSource((HeadshotSource)e.Count, e.Message);
                        break;
                    case HeadshotEventType.Error:
                        Debug.LogWarning("Headshot: " + e.Message);
                        break;
                    case HeadshotEventType.EventsDropped:
                        Debug.LogWarning($"Headshot: {e.Count} events were dropped before they were read");
                        break;
                    case HeadshotEventType.Failed:
                        Debug.LogError("Headshot head tracking stopped: " + e.Message);
                        Close();
                        Set(HeadshotTrackerStatus.Failed, e.Message);
                        return;
                }
            }
            if (!SessionLive()) return;
            var status = session.Poll();
            bool started = status.State == HeadshotState.Started;
            LockOn = status.LockOn;
            LockingOn = started && Source == HeadshotSource.Webcam && LockOn < 1f && status.FramesRead > framesAtStart;
            noHeadFor = LockingOn && !status.Tracking ? noHeadFor + Time.unscaledDeltaTime : 0;
            LockingOn &= noHeadFor < NoHeadSeconds;
            ShowLock(started, status.Tracking);
            bool lost = Status == HeadshotTrackerStatus.CameraLost;
            switch (status.State)
            {
                case HeadshotState.Loading:
                    if (!lost) Set(HeadshotTrackerStatus.Loading, "");
                    break;
                case HeadshotState.Ready:
                    if (!lost) Set(HeadshotTrackerStatus.Off, "");
                    break;
                case HeadshotState.Starting: Set(HeadshotTrackerStatus.Starting, ""); break;
                case HeadshotState.Started:
                    string origin = Source == HeadshotSource.OpenTrack ? "OpenTrack" : Source == HeadshotSource.OpenTrackRemote ? "OpenTrack from another machine" : "";
                    Set(status.Tracking ? HeadshotTrackerStatus.Tracking : HeadshotTrackerStatus.NoFace, origin);
                    break;
            }
        }

        void ShowLock(bool started, bool tracking)
        {
            if (!lockOnScreen || !started)
            {
                if (lockScreen != null) lockScreen.Clear();
                return;
            }
            if (lockScreen == null)
            {
                if (!LockingOn) return;
                lockScreen = gameObject.AddComponent<HeadshotLockOnScreen>();
                lockScreen.hideFlags = HideFlags.HideAndDontSave;
                lockScreen.Clear();
            }
            lockScreen.Step(Time.unscaledDeltaTime, LockingOn, LockOn, tracking, lockOnText, lockOnColours, lockOnLanguage);
        }

        void LateUpdate()
        {
            if (!SessionLive()) return;
            // (Before there is a centre a pose is the camera's view of the head, which would throw the view aside.)
            HeadshotPose pose = default;
            HasPose = LockOn == 1f && session.TryPoseAt(HeadshotSession.NowNs(), out pose);
            Pose = pose;
            if (HasPose)
            {
                ToUnity(pose, out shownPosition, out shownRotation);
            }
            else
            {
                float k = 1f - Mathf.Exp(-SettlePerSecond * Time.unscaledDeltaTime);
                shownPosition = Vector3.Lerp(shownPosition, Vector3.zero, k);
                shownRotation = Quaternion.Slerp(shownRotation, Quaternion.identity, k);
            }
            Apply();
        }

        internal void Apply()
        {
            if (rested != pivot)
            {
                Restore();
                rested = pivot;
                if (pivot != null)
                {
                    restPosition = pivot.localPosition;
                    restRotation = pivot.localRotation;
                }
            }
            aimTraced = false;
            viewMoved = false;
            if (pivot == null)
            {
                GiveBackReticle();
                return;
            }
            pivot.localPosition = restPosition + restRotation * shownPosition;
            pivot.localRotation = restRotation * shownRotation;
            viewMoved = shownPosition.sqrMagnitude > 1e-8f || Quaternion.Angle(shownRotation, Quaternion.identity) > 0.01f;
            if (takenReticle != reticle || !viewMoved) GiveBackReticle();
            if (viewMoved && reticle != null) PlaceReticle();
        }

        void PlaceReticle()
        {
            var camera = pivot.GetComponentInChildren<Camera>();
            var parent = reticle.parent as RectTransform;
            if (camera == null || parent == null) return;
            var canvas = reticle.GetComponentInParent<Canvas>(true);
            if (canvas != null && canvas.rootCanvas.renderMode == RenderMode.WorldSpace)
            {
                if (warnedReticle != reticle) Debug.LogWarning($"Headshot: the reticle {reticle.name} is on a World Space canvas, so it will not be moved; it has to be on a Screen Space canvas");
                warnedReticle = reticle;
                return;
            }
            if (takenReticle == null)
            {
                takenReticle = reticle;
                takenPosition = reticle.localPosition;
            }
            Vector3 screen = AimScreen(camera);
            if (screen.z <= 0)
            {
                if (!reticleHidden && reticle.gameObject.activeSelf)
                {
                    reticle.gameObject.SetActive(false);
                    reticleHidden = true;
                }
                return;
            }
            if (reticleHidden)
            {
                reticle.gameObject.SetActive(true);
                reticleHidden = false;
            }
            // (Unity draws a Screen Space Camera canvas with no camera as an overlay, which takes no camera here either.)
            var canvasCamera = canvas == null || canvas.rootCanvas.renderMode == RenderMode.ScreenSpaceOverlay ? null : canvas.rootCanvas.worldCamera;
            if (RectTransformUtility.ScreenPointToLocalPointInRectangle(parent, screen, canvasCamera, out var local))
                reticle.localPosition = new Vector3(local.x, local.y, reticle.localPosition.z);
        }

        // Where the aim falls in the camera's picture, with its depth: the camera as it stands now, but for the head (the
        // same transforms from the pivot's parent down, with the pivot at its rest), along its forward to what it hit.
        // The ray is cast once a frame, as Unreal's plugin traces once a tick.
        Vector3 AimScreen(Camera camera)
        {
            var rest = Matrix4x4.TRS(restPosition, restRotation, pivot.localScale);
            var aim = (pivot.parent != null ? pivot.parent.localToWorldMatrix : Matrix4x4.identity) * rest * pivot.worldToLocalMatrix * camera.transform.localToWorldMatrix;
            Vector3 from = aim.MultiplyPoint3x4(Vector3.zero);
            Vector3 forward = aim.MultiplyVector(Vector3.forward).normalized;
            if (!aimTraced)
            {
                aimDistance = AimDistance(camera.transform, from, forward);
                aimTraced = true;
            }
            return camera.WorldToScreenPoint(from + forward * aimDistance);
        }

        // To the first hit that is not the player's own, ray after ray past the player's colliders (a ray that starts
        // inside a collider does not hit it).
        float AimDistance(Transform camera, Vector3 from, Vector3 forward)
        {
            Transform player = camera;
            while (player != null && !player.TryGetComponent<Rigidbody>(out _) && !player.TryGetComponent<CharacterController>(out _))
                player = player.parent;
            float travelled = 0;
            while (Physics.Raycast(from + forward * travelled, forward, out var hit, reticleRange - travelled, reticleLayers, QueryTriggerInteraction.Ignore))
            {
                travelled += hit.distance;
                if (player == null || !hit.collider.transform.IsChildOf(player)) return travelled;
                travelled += 0.001f;
            }
            return reticleRange;
        }

        void GiveBackReticle()
        {
            if (takenReticle != null)
            {
                takenReticle.localPosition = takenPosition;
                if (reticleHidden) takenReticle.gameObject.SetActive(true);
            }
            takenReticle = null;
            reticleHidden = false;
        }

        void Restore()
        {
            if (rested == null) return;
            rested.localPosition = restPosition;
            rested.localRotation = restRotation;
        }

        internal void Close()
        {
            session?.Dispose();
            session = null;
            Source = HeadshotSource.Webcam;
            HasPose = false;
            LockOn = 0;
            LockingOn = false;
            framesAtStart = 0;
            noHeadFor = 0;
            if (lockScreen != null) lockScreen.Clear();
            shownPosition = Vector3.zero;
            shownRotation = Quaternion.identity;
            viewMoved = false;
            aimTraced = false;
            Restore();
            GiveBackReticle();
            rested = null;
        }

        // (A session disposed through Session is let go once, where it is next used, not thrown on every frame.)
        bool SessionLive()
        {
            if (session == null) return false;
            if (session.IsOpen) return true;
            Close();
            Unavailable("the session was disposed outside this component");
            return false;
        }

        void Unavailable(string why)
        {
            Debug.LogWarning("Headshot head tracking is off: " + why);
            Set(HeadshotTrackerStatus.Unavailable, why);
        }

        // (A centre is kept per camera and field of view: the library refuses one taken at another field of view,
        // and one from another camera would be wrong even if taken.)
        string CentreKey() => "headshot.centre." + openCamera + "@" + sessionFov.ToString("0.###", CultureInfo.InvariantCulture);

        void Set(HeadshotTrackerStatus status, string message)
        {
            if (status == Status && message == StatusMessage) return;
            Status = status;
            StatusMessage = message;
            StatusChanged?.Invoke(status, message);
        }

        void SetSource(HeadshotSource source, string message)
        {
            if (source == Source) return;
            Source = source;
            SourceChanged?.Invoke(source, message);
        }

        // A port the library refuses is put back to the one it listens on, as a field of view is.
        void ApplyOpenTrackPort()
        {
            int asked = opentrackPort;
            bool taken = false;
            Ask(() => { session.SetOpenTrackPort(asked); taken = true; }, false);
            if (taken) sessionPort = asked;
            else opentrackPort = sessionPort;
        }

        void ApplyOpenTrackLocalOnly()
        {
            bool asked = opentrackLocalOnly;
            bool taken = false;
            Ask(() => { session.SetOpenTrackLocalOnly(asked); taken = true; }, false);
            if (taken) sessionLocalOnly = asked;
            else opentrackLocalOnly = sessionLocalOnly;
        }

        void ApplyOpenTrackResponse()
        {
            bool asked = opentrackResponse;
            bool taken = false;
            Ask(() => { session.SetOpenTrackResponse(asked); taken = true; }, false);
            if (taken) sessionResponse = asked;
            else opentrackResponse = sessionResponse;
        }
    }
}
