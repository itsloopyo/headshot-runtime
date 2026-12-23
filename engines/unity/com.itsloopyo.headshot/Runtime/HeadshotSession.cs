// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

using System;
using System.Collections.Generic;
using System.IO;
using UnityEngine;

namespace Itsloopyo.Headshot
{
    public enum HeadshotState { Loading = 0, Ready = 1, Starting = 2, Started = 3, Failed = 4 }

    public enum HeadshotEventType
    {
        Ready = 1, Started = 2, StartFailed = 3, Ended = 4, CameraClosed = 5, Cameras = 6, CentreTaken = 7,
        CentreMissed = 8, CentreSet = 9, CentreRefused = 10, Error = 11, Failed = 12, EventsDropped = 13,
        /// <summary>The poses come from elsewhere now: <see cref="HeadshotEvent.Count"/> is the
        /// <see cref="HeadshotSource"/>, the message why.</summary>
        Source = 14,
        /// <summary>The centre was levelled by the camera's measured tilt: <see cref="HeadshotSession.Kept"/> gives it,
        /// to keep in place of the one kept before.</summary>
        CentreLevelled = 15,
        /// <summary>A recenter was asked while an OpenTrack sender is followed, and nothing was done: the sender is
        /// recentred in the sender. The message is words to show the player.</summary>
        RecenterExternal = 16,
    }

    /// <summary>One axis of a pose.</summary>
    public enum HeadshotAxis { Yaw = 0, Pitch = 1, Roll = 2, X = 3, Y = 4, Z = 5 }

    /// <summary>Where the poses come from.</summary>
    public enum HeadshotSource
    {
        /// <summary>The session's camera, or frames pushed in.</summary>
        Webcam = 0,
        /// <summary>An OpenTrack sender on this machine.</summary>
        OpenTrack = 1,
        /// <summary>An OpenTrack sender on another machine.</summary>
        OpenTrackRemote = 2,
    }

    /// <summary>A head pose relative to the centre (an OpenTrack sender's own centre while one is followed), on
    /// OpenTrack's axes: X, Y and Z are sway, heave and surge in
    /// centimetres, Yaw, Pitch and Roll degrees. <see cref="HeadshotTracker.ToUnity"/> turns it into a transform.</summary>
    public struct HeadshotPose
    {
        public double X, Y, Z, Yaw, Pitch, Roll;
        /// <summary>When its frame was captured, on <see cref="HeadshotSession.NowNs"/>'s clock.</summary>
        public long CaptureNs;
        /// <summary>The first pose from a new centre.</summary>
        public bool Recentered;
    }

    public struct HeadshotStatus
    {
        public HeadshotState State;
        /// <summary>A head is followed.</summary>
        public bool Tracking;
        /// <summary>The last frame read gave a pose.</summary>
        public bool HasPose;
        public HeadshotPose Pose;
        public ulong FramesRead, Poses, LateFrames, LatePoses;
        /// <summary>How near the tracker is to its first centre: 0 with no head or one moving, up towards 1 while the head
        /// keeps still, and exactly 1 once there is a centre, taken or given, or an OpenTrack sender is followed. Poses
        /// before then are the camera's view of the head.</summary>
        public float LockOn;
        public float RateHz, LatencyP50Ms, LatencyP95Ms, CameraHz;
    }

    public struct HeadshotEvent
    {
        public HeadshotEventType Type;
        public string Message;
        public int Width, Height;
        public double Fps;
        public ulong Count;
    }

    public struct HeadshotCamera
    {
        public string Id, Name;
    }

    public sealed class HeadshotException : Exception
    {
        public readonly int Code;

        public HeadshotException(int code, string message) : base(message) => Code = code;
    }

    /// <summary>A session of the C API (headshot_engine.h), a call for each of its calls; its pose leaves out the
    /// quaternion. Calls that fail throw a
    /// <see cref="HeadshotException"/> with the library's code and message. Nothing here waits, except
    /// <see cref="Open"/> the first time a version runs, as it copies the models out of the game's resources.
    /// <see cref="HeadshotTracker"/> drives one and turns every failure into a status.
    /// Dispose it: it has no finalizer, and the library keeps one session at a time in a process.</summary>
    public sealed class HeadshotSession : IDisposable
    {
        public const int ErrState = -4;
        public const int ErrBusy = -5;
        public const int ErrCameraText = -7;
        /// <summary>For <see cref="Open"/>'s cameraTilt: measured, the default.</summary>
        public const int CameraTiltDefault = 0;
        public const int CameraTiltOn = 1;
        public const int CameraTiltOff = 2;

        // Each a resource under Resources/Headshot (its extension, .bytes or .txt, left off) and a file in the models
        // folder. Each folder goes with its own licence: the Headshot Model Licence in headshot, CC BY 4.0 in geocalib.
        static readonly string[] Models =
        {
            "headshot/pose-c5-int8conv.onnx", "headshot/head-localizer.onnx", "headshot/head-landmarks.onnx", "headshot/LICENSE",
            "geocalib/geocalib-pinhole-int8w.onnx", "geocalib/LICENSE",
        };

        IntPtr handle;
        readonly byte[] message = new byte[4096];

        /// <summary>Whether the library loads here, and why not: a missing or wrong library is a reason, never an
        /// exception for the game.</summary>
        public static bool Available(out string why)
        {
            try
            {
                uint abi = Native.headshot_engine_abi_version();
                why = abi == Native.AbiVersion ? null : $"headshot_engine has ABI version {abi}, but this package was built for {Native.AbiVersion}";
            }
            catch (DllNotFoundException e) { why = $"headshot_engine did not load: {e.Message}"; }
            catch (EntryPointNotFoundException e) { why = $"headshot_engine is not the library this package was built for: {e.Message}"; }
            catch (BadImageFormatException e) { why = $"headshot_engine is built for another system: {e.Message}"; }
            return why == null;
        }

        public static long NowNs() => Native.headshot_engine_now_ns();

        public static string Version()
        {
            var buf = new byte[64];
            Native.headshot_engine_version(buf, (UIntPtr)buf.Length);
            return Native.FromUtf8(buf);
        }

        /// <summary>A new session, loading its nets on its own thread (<see cref="HeadshotState.Loading"/> until
        /// <see cref="HeadshotEventType.Ready"/>). <paramref name="modelsDir"/> null takes the package's models,
        /// copied out once to <see cref="Application.persistentDataPath"/>. <paramref name="cameraTilt"/>
        /// (<see cref="CameraTiltDefault"/>, <see cref="CameraTiltOn"/> or <see cref="CameraTiltOff"/>): whether the
        /// camera's tilt is measured from its first frames and again at each recenter and the centre levelled by it.</summary>
        public static HeadshotSession Open(string modelsDir = null, double fovDeg = 0, int backend = 0, bool normalPriority = false, int cameraTilt = CameraTiltDefault)
        {
            var models = Native.Utf8(modelsDir ?? ExtractModels(cameraTilt != CameraTiltOff));
            var pinned = System.Runtime.InteropServices.GCHandle.Alloc(models, System.Runtime.InteropServices.GCHandleType.Pinned);
            try
            {
                var config = new Native.Config
                {
                    size = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Native.Config>(),
                    backend = backend,
                    models_dir = pinned.AddrOfPinnedObject(),
                    fov_deg = fovDeg,
                    normal_priority = normalPriority ? 1 : 0,
                    camera_tilt = cameraTilt,
                };
                Check(Native.headshot_session_new(ref config, out var handle));
                var session = new HeadshotSession { handle = handle };
#if UNITY_EDITOR
                Opened = session;
                OpenedPlaying = Application.isPlaying;
#endif
                return session;
            }
            finally
            {
                pinned.Free();
            }
        }

        /// <summary>The package's models on disk, where ONNX Runtime can read them: copied out of the game's
        /// resources the first time, into a folder per version (a model's name never changes what is in it). Other
        /// versions' folders, left by an earlier version of the game, are removed.</summary>
        public static string ExtractModels() => ExtractModels(true);

        /// <summary>As <see cref="ExtractModels()"/>, leaving out GeoCalib's tilt net (about 30 MB) when
        /// <paramref name="cameraTilt"/> is false, as a session with the tilt off never reads it.</summary>
        public static string ExtractModels(bool cameraTilt)
        {
            string root = Path.Combine(Application.persistentDataPath, "headshot");
            string dir = Path.Combine(root, "models-" + Version());
            Directory.CreateDirectory(dir);
            foreach (var old in Directory.GetDirectories(root, "models-*"))
            {
                if (string.Equals(Path.GetFullPath(old), Path.GetFullPath(dir), StringComparison.OrdinalIgnoreCase)) continue;
                // (Only tidying: a folder that cannot go now, say a file another copy of the game holds open, stays.)
                try { Directory.Delete(old, true); }
                catch (IOException e) { Debug.LogWarning($"Headshot: {old} could not be removed: {e.Message}"); }
                catch (UnauthorizedAccessException e) { Debug.LogWarning($"Headshot: {old} could not be removed: {e.Message}"); }
            }
            foreach (var name in Models)
            {
                if (!cameraTilt && name.StartsWith("geocalib/", StringComparison.Ordinal)) continue;
                string to = Path.Combine(dir, name);
                if (File.Exists(to)) continue;
                Directory.CreateDirectory(Path.GetDirectoryName(to));
                var asset = Resources.Load<TextAsset>("Headshot/" + name);
                if (asset == null) throw new HeadshotException(0, $"the package's Resources/Headshot/{name} is missing");
                File.WriteAllBytes(to + ".part", asset.bytes);
                File.Move(to + ".part", to);
                Resources.UnloadAsset(asset);
            }
            return dir;
        }

        static void Check(int code)
        {
            if (code < 0) throw new HeadshotException(code, Native.LastError());
        }

        IntPtr Handle => handle != IntPtr.Zero ? handle : throw new ObjectDisposedException(nameof(HeadshotSession));

        /// <summary>Lets the session go at once; its thread closes the camera and drops the nets.</summary>
        public void Dispose()
        {
            if (handle == IntPtr.Zero) return;
            Native.headshot_session_free(handle);
            handle = IntPtr.Zero;
#if UNITY_EDITOR
            if (Opened == this) Opened = null;
#endif
        }

        public bool IsOpen => handle != IntPtr.Zero;

        // (Worked out once: these are asked for every frame.)
        static readonly uint PollSize = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Native.Poll>();
        static readonly uint PoseSize = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Native.Pose>();
        static readonly uint EventSize = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Native.Event>();

        public HeadshotStatus Poll()
        {
            var p = new Native.Poll { size = PollSize };
            Check(Native.headshot_session_poll(Handle, ref p));
            return new HeadshotStatus
            {
                State = (HeadshotState)p.state,
                Tracking = p.tracking != 0,
                HasPose = p.has_pose != 0,
                Pose = ToPose(p.pose),
                FramesRead = p.frames_read,
                Poses = p.poses,
                LateFrames = p.late_frames,
                LatePoses = p.late_poses,
                LockOn = p.lock_on,
                RateHz = p.rate_hz,
                LatencyP50Ms = p.latency_p50_ms,
                LatencyP95Ms = p.latency_p95_ms,
                CameraHz = p.camera_hz,
            };
        }

        /// <summary>The pose to draw at <paramref name="nowNs"/>, carried on past the last frame at the head's speed
        /// and eased; false while no head is followed.</summary>
        public bool TryPoseAt(long nowNs, out HeadshotPose pose)
        {
            var p = new Native.Pose { size = PoseSize };
            int got = Native.headshot_session_pose_at(Handle, nowNs, ref p);
            Check(got);
            pose = ToPose(p);
            return got == 1;
        }

        public bool TryNextEvent(out HeadshotEvent e)
        {
            var raw = new Native.Event { size = EventSize };
            int got = Native.headshot_session_next_event(Handle, ref raw, message, (UIntPtr)message.Length);
            Check(got);
            e = new HeadshotEvent
            {
                Type = (HeadshotEventType)raw.type,
                // (A message the buffer could not hold is cut: say so.)
                Message = got == 1 ? Native.FromUtf8(message) + (raw.message_len >= message.Length ? "\u2026" : "") : "",
                Width = (int)raw.width,
                Height = (int)raw.height,
                Fps = raw.fps,
                Count = raw.count,
            };
            return got == 1;
        }

        /// <summary>Asks for the list of cameras; <see cref="HeadshotEventType.Cameras"/> says when
        /// <see cref="Cameras"/> has it.</summary>
        public void ListCameras() => Check(Native.headshot_session_list_cameras(Handle));

        public List<HeadshotCamera> Cameras()
        {
            int count = Native.headshot_session_camera_count(Handle);
            Check(count);
            var all = new List<HeadshotCamera>(count);
            var id = new byte[1024];
            var name = new byte[1024];
            for (uint i = 0; i < count; i++)
            {
                Check(Native.headshot_session_camera_at(Handle, i, id, (UIntPtr)id.Length, name, (UIntPtr)name.Length));
                all.Add(new HeadshotCamera { Id = Native.FromUtf8(id), Name = Native.FromUtf8(name) });
            }
            return all;
        }

        /// <summary>The camera open now (<see cref="HeadshotState.Started"/>).</summary>
        public HeadshotCamera Camera()
        {
            var id = new byte[1024];
            var name = new byte[1024];
            Check(Native.headshot_session_camera(Handle, id, (UIntPtr)id.Length, name, (UIntPtr)name.Length));
            return new HeadshotCamera { Id = Native.FromUtf8(id), Name = Native.FromUtf8(name) };
        }

        /// <summary>Opens the camera with this id, or the system's default for null or empty.</summary>
        public void Start(string cameraId = null) => Check(Native.headshot_session_start(Handle, string.IsNullOrEmpty(cameraId) ? null : Native.Utf8(cameraId)));

        public void Stop() => Check(Native.headshot_session_stop(Handle));

        /// <summary>A frame from the game's own camera: <paramref name="height"/> rows of <paramref name="width"/>
        /// bytes of luma, each <paramref name="stride"/> bytes after the last, captured at
        /// <paramref name="captureNs"/> (<see cref="NowNs"/>). Only while no camera of the session's is open.</summary>
        public void PushFrame(byte[] luma, int stride, int width, int height, long captureNs)
        {
            if (luma == null || width <= 0 || height <= 0 || stride < width || luma.LongLength < (long)stride * (height - 1) + width)
                throw new ArgumentException($"a frame of {width} by {height} with rows {stride} bytes apart is not valid, or does not fit in the {luma?.Length ?? 0} bytes given");
            Check(Native.headshot_session_push_frame(Handle, luma, (UIntPtr)stride, (uint)width, (uint)height, captureNs));
        }

        public void Recenter() => Check(Native.headshot_session_recenter(Handle));

        public void SetFov(double fovDeg) => Check(Native.headshot_session_set_fov(Handle, fovDeg));

        /// <summary>The smoothing: <paramref name="filter"/> "off", "accela", "one-euro", "steady" or "headlock";
        /// the amounts from 0 to 1; <paramref name="afterHeadlockFilter"/> "one-euro", "accela" or null.</summary>
        public void SetSmoothing(string filter, double amount, double headlockMoves = 0.25, double afterHeadlock = 0.35, string afterHeadlockFilter = null) =>
            Check(Native.headshot_session_set_smoothing(Handle, Native.Utf8(filter), amount, headlockMoves, afterHeadlock, Native.Utf8(afterHeadlockFilter)));

        public void SetCentre(string kept) => Check(Native.headshot_session_set_centre(Handle, Native.Utf8(kept)));

        /// <summary>The centre last taken, to keep with the game's settings; null before one is taken.</summary>
        public string Kept()
        {
            var buf = new byte[4096];
            int len = Native.headshot_session_kept(Handle, buf, (UIntPtr)buf.Length);
            Check(len);
            if (len >= buf.Length) throw new HeadshotException(0, $"the kept centre is {len} bytes, longer than this package reads");
            return len == 0 ? null : Native.FromUtf8(buf);
        }

        /// <summary>The UDP port OpenTrack poses are listened for on while tracking is on, 1 to 65535, or 0 for
        /// none; 4242 until set. From a sender's first packet its poses are the session's and the camera is let go;
        /// one second with none and the camera opens again (<see cref="HeadshotEventType.Source"/> each time).</summary>
        public void SetOpenTrackPort(int port) => Check(Native.headshot_session_set_opentrack_port(Handle, port));

        /// <summary>True: OpenTrack is listened for on 127.0.0.1 alone, so only a sender on this machine sending to
        /// 127.0.0.1 is heard. False, the default: on every network the machine is on, so a sender on another machine
        /// (a phone) is heard too.</summary>
        public void SetOpenTrackLocalOnly(bool localOnly) => Check(Native.headshot_session_set_opentrack_local_only(Handle, localOnly ? 1 : 0));

        /// <summary>How far one axis of the pose goes for how far the head went, the last thing done to each pose; one to
        /// one until set. The sensitivity, 0.1 to 5, scales what the curve gives. The curve goes through up to 5 points
        /// each way, x how far the head is from the centre and y what that becomes at a sensitivity of 1, in degrees or
        /// centimetres. With <paramref name="neg"/> null the positive side is used both ways; a side with no points is one
        /// to one.</summary>
        public void SetResponse(HeadshotAxis axis, double sensitivity, Vector2[] pos = null, Vector2[] neg = null)
        {
            double[] p = Doubles(pos), n = Doubles(neg);
            Check(Native.headshot_session_set_response(Handle, (int)axis, sensitivity, neg == null ? 1 : 0, p, (uint)(p.Length / 2), n, (uint)(n.Length / 2)));
        }

        static double[] Doubles(Vector2[] points)
        {
            if (points == null) return Array.Empty<double>();
            var all = new double[points.Length * 2];
            for (int i = 0; i < points.Length; i++) (all[2 * i], all[2 * i + 1]) = (points[i].x, points[i].y);
            return all;
        }

        /// <summary>The curves of all six axes at once: "even" (one to one), "cockpit" or "look-behind". The
        /// sensitivities stay.</summary>
        public void SetResponsePreset(string preset) => Check(Native.headshot_session_set_response_preset(Handle, Native.Utf8(preset)));

        /// <summary>True: an OpenTrack sender's poses are shaped by the response too. False, the default: they are used
        /// as the sender sends them, since OpenTrack has curves of its own.</summary>
        public void SetOpenTrackResponse(bool on) => Check(Native.headshot_session_set_opentrack_response(Handle, on ? 1 : 0));

        /// <summary>Where the poses come from now.</summary>
        public HeadshotSource Source()
        {
            int source = Native.headshot_session_source(Handle);
            Check(source);
            return (HeadshotSource)source;
        }

        static HeadshotPose ToPose(Native.Pose p) => new HeadshotPose
        {
            X = p.x, Y = p.y, Z = p.z, Yaw = p.yaw, Pitch = p.pitch, Roll = p.roll, CaptureNs = p.capture_ns, Recentered = p.recentered != 0,
        };

#if UNITY_EDITOR
        // The editor keeps the library loaded across play sessions and assembly reloads: a session left open
        // through either would hold the camera and refuse the next. Freed here, never from a finalizer: on a
        // reload whoever opened it, and once back in edit mode one that play mode opened. (Not as play mode is left:
        // the scene's components still run an Update after that, on a session freed under them.)
        static HeadshotSession Opened;
        static bool OpenedPlaying;

        [UnityEditor.InitializeOnLoadMethod]
        static void FreeOnLeaving()
        {
            UnityEditor.AssemblyReloadEvents.beforeAssemblyReload += () => Opened?.Dispose();
            UnityEditor.EditorApplication.playModeStateChanged += change =>
            {
                if (change == UnityEditor.PlayModeStateChange.EnteredEditMode && OpenedPlaying) Opened?.Dispose();
            };
        }
#endif
    }
}
