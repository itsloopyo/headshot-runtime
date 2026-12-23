// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

package com.itsloopyo.headshot

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.ImageFormat
import android.graphics.SurfaceTexture
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.hardware.camera2.params.StreamConfigurationMap
import android.hardware.display.DisplayManager
import android.media.Image
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.os.SystemClock
import android.util.Range
import android.util.Size
import android.view.Display
import android.view.Surface
import java.io.File
import java.util.concurrent.ExecutionException
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Head tracking by the device's front camera, for a game to poll: the camera, the tracker, the
 * centre levelled by the rotation sensor, the smoothing and the poses between camera frames.
 *
 * Make one for the activity, call [resume] and [pause] from its onResume and onPause and [close]
 * from its onDestroy, and [start] and [stop] as the player turns head tracking on and off. The
 * camera is open only between [start] and [stop], and only while resumed: otherwise there is no
 * camera, no thread and no net. The app asks for the camera permission itself, before [start]:
 * without it [start] fails, and [permissionMissing] says so.
 *
 * Once a drawn frame, take [poseAt] and read [state], [message] and [prompt]. Nothing calls back
 * unless the app sets [frames]. Every member may be called from any thread and none waits for the
 * camera. One session at a time.
 *
 * [handheld] is for a device in the player's hands: turning around with it does not turn the
 * view, and the face is upright on the display. False is for one on a stand, maybe across the
 * room: the picture is larger, the face is upright by gravity whichever way the display is, and
 * a turn of the device is taken out of the pose, which needs a gyroscope. [poseReads] is
 * [HeadshotTracker.setPoseReads]'s: the default is two, as four took a Galaxy A54 longer than its
 * camera's 33 ms a picture. A camera faster than [mostFps] is run at that: more costs processor
 * time, and [poseAt] draws between the pictures. [threadPriority] is the tracking thread's
 * (android.os.Process).
 */
class HeadshotSession @JvmOverloads constructor(
    context: Context,
    private val handheld: Boolean = true,
    private val poseReads: String = "two",
    /** May be changed at any time. */
    @Volatile var smoothing: HeadshotTracker.Smoothing = HeadshotTracker.Smoothing(),
    private val mostFps: Int = 30,
    private val threadPriority: Int = Process.THREAD_PRIORITY_DEFAULT,
) : AutoCloseable {
    enum class State {
        /** Off, or stopped. */
        OFF,
        /** On, with the camera closed until [resume]. */
        PAUSED,
        /** The nets are loading or the camera is opening. */
        STARTING,
        /** The camera gives pictures. */
        STARTED,
        /** It could not start, or it ended: [message] says why. [start] tries again. */
        FAILED,
    }

    /** What the player is being waited on for. */
    enum class Prompt {
        NONE,
        /** The first centre since the camera opened, or one asked for by [recenter]: look at the middle of the screen and keep still. */
        LOOK_AND_KEEP_STILL,
        /** The same, because the device was tipped or the screen turned. */
        DEVICE_MOVED,
    }

    /** A camera picture, and what the tracker made of it. */
    class Frame internal constructor(
        /** YUV_420_888, as the sensor lies and not mirrored. Closed once [frames] returns. */
        val image: Image,
        /** The turn, in degrees clockwise, that stands the picture upright. */
        val turnDeg: Int,
        /** The display rotation the picture is upright at. */
        val displayDeg: Int,
        /** On SystemClock.elapsedRealtimeNanos's clock. */
        val captureNs: Long,
        /** When the tracking thread took it up, on the same clock. */
        val takenUpNs: Long,
        /** What the tracker read in it, before the centre and the smoothing. Null while [tracks] is false or the nets are loading. */
        val read: HeadshotTracker.Read?,
        /** The pose read, centred but not smoothed. */
        val centred: HeadshotTracker.Pose?,
        /** The pose, centred and smoothed. It is given before the first still head too, then from the first head seen. */
        val pose: HeadshotTracker.Pose?,
        /** Whether a centre was taken on it. */
        val taken: HeadshotCentre.Taken,
        private val tracker: HeadshotTracker?,
    ) {
        /** [HeadshotTracker.status], to be asked for before [frames] returns. Null when [read] is. */
        fun status(): String? = tracker?.status()
    }

    /**
     * Called with each picture once the tracker has read it, for an app that streams the picture
     * or sends the poses on. It runs on the tracking thread, so the next picture waits for it, and
     * one last call can come after [stop]. Anything it throws fails the session.
     */
    @Volatile var frames: ((Frame) -> Unit)? = null

    /**
     * False leaves the tracker out, and the camera runs for [frames] and the preview alone, as for
     * an app that has another tracker to choose. The camera stays open when it changes.
     */
    @Volatile var tracks = true

    // (Not at once: an activity's fields are made before it has a context to ask.)
    private val app by lazy { context.applicationContext }
    private val lock = ReentrantLock()
    // These four are read and written holding the lock.
    private var wanted = false
    private var resumed = false
    private var running: Run? = null
    /** The last run's thread, which the next waits for: it may still be closing the camera. */
    private var last: Thread? = null
    private var preview: Shown? = null

    /** Which way up the device last was on its stand, and when: a camera opened again soon after goes on from it. */
    @Volatile private var stood: Pair<Int, Long>? = null
    /** The camera's last shutter and gain, which the next run begins with. */
    @Volatile private var lit: Light? = null

    @Volatile var state = State.OFF
        private set
    /** Why [state] is [State.FAILED], in words for the player; null otherwise. */
    @Volatile var message: String? = null
        private set
    /** [start] failed because the app does not have the camera permission. */
    @Volatile var permissionMissing = false
        private set
    /** It failed because the camera was in use or was taken by another app: [start] may work once that is done with it. */
    @Volatile var cameraTaken = false
        private set
    /** Whether the last picture read had a head in it. */
    @Volatile var tracking = false
        private set
    @Volatile var prompt = Prompt.NONE
        private set
    /** How near the centre [prompt] waits for is to being taken, 0 to 1. */
    @Volatile var lockOn = 0.0
        private set
    @Volatile private var fill: HeadshotFill? = null

    /** The player turned head tracking on. */
    fun start() = lock.withLock {
        if (wanted) return@withLock
        wanted = true
        begin()
    }

    /** The player turned head tracking off. */
    fun stop() = lock.withLock {
        wanted = false
        end()
        show(State.OFF)
    }

    /** From the activity's onResume. */
    fun resume() = lock.withLock {
        resumed = true
        if (wanted && running == null) begin()
    }

    /** From the activity's onPause: another app may want the camera. A new centre is taken after [resume]. */
    fun pause() = lock.withLock {
        resumed = false
        if (wanted) {
            end()
            show(State.PAUSED)
        }
    }

    /** Where the head is, once it keeps still, becomes straight ahead. False while the camera is not followed yet. */
    @JvmOverloads
    fun recenter(reason: HeadshotCentre.Reason = HeadshotCentre.Reason.MANUAL): Boolean = lock.withLock { running?.recenter(reason) ?: false }

    /** What a preview's surface is to be given: [size] (SurfaceHolder.setFixedSize or SurfaceTexture.setDefaultBufferSize), as the sensor lies, and the camera's SENSOR_ORIENTATION. */
    class PreviewFormat internal constructor(val size: Size, val sensorDeg: Int)

    /** The preview's format, or null where the front camera can't be used: [start] then says why. */
    fun previewFormat(): PreviewFormat? {
        val front = try {
            front()
        } catch (e: Lost) {
            return null
        } catch (e: CameraAccessException) {
            return null
        }
        // (Every camera runs a preview no larger than the screen beside the tracker's pictures.)
        val screen = app.resources.displayMetrics.let { minOf(it.widthPixels, it.heightPixels) }
        val sizes = front.streams.getOutputSizes(SurfaceTexture::class.java).orEmpty()
            .filter { it.width * front.height == it.height * front.width && it.width <= front.width }
        val size = sizes.filter { minOf(it.width, it.height) <= screen }.maxByOrNull { it.width } ?: sizes.minByOrNull { it.width } ?: return null
        return PreviewFormat(size, front.sensorDeg)
    }

    /**
     * Shows the camera's picture on [surface] too, set up by [previewFormat], or on none. It may
     * change while the camera is open. Call it with null when the surface is destroyed.
     */
    fun setPreview(surface: Surface?) = lock.withLock {
        preview = surface?.let(::Shown)
        running?.configureAgain()
        Unit
    }

    /**
     * Writes the head pose to draw now to [out], of ten doubles: x, y and z in centimetres and yaw,
     * pitch and roll in degrees, on OpenTrack's axes and relative to the centre, then the same
     * rotation as qw, qx, qy, qz. False, with [out] untouched, while there is none: ease the view
     * back. Call it once a drawn frame.
     */
    fun poseAt(out: DoubleArray): Boolean = fill?.at(SystemClock.elapsedRealtimeNanos(), out) ?: false

    override fun close() = stop()

    // The rest of these are called holding the lock.

    private fun begin() {
        if (!resumed) return show(State.PAUSED)
        if (app.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            wanted = false
            return show(State.FAILED, "the app isn't allowed to use the camera", noPermission = true)
        }
        show(State.STARTING)
        running = Run(last).also {
            last = it.thread
            it.thread.start()
        }
    }

    private fun end() {
        running?.end()
        running = null
    }

    private fun show(now: State, why: String? = null, noPermission: Boolean = false, taken: Boolean = false) {
        cameraTaken = taken
        message = why
        permissionMissing = noPermission
        state = now
        tracking = false
        prompt = Prompt.NONE
        lockOn = 0.0
        fill?.close()
        fill = null
    }

    /** Done only for the run that still stands, holding the session's lock. */
    private inline fun from(run: Run, what: () -> Unit) = lock.withLock { if (running === run) what() }

    private fun failed(run: Run, why: String, taken: Boolean = false) = from(run) {
        wanted = false
        end()
        show(State.FAILED, why, taken = taken)
    }

    /** The camera lost, or not to be had. */
    private class Lost(why: String, val taken: Boolean = false) : Exception(why)
    private class Picture(val image: Image, val captureNs: Long)
    private class Front(
        val id: String, val traits: CameraCharacteristics, val streams: StreamConfigurationMap,
        val width: Int, val height: Int, val fps: Range<Int>, val frameNs: Long, val fovDeg: Double,
    ) {
        val sensorDeg = traits.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0
    }
    /** A preview as it was set: a SurfaceView gives the same Surface again for each new one behind it. */
    private class Shown(val surface: Surface)
    /** A camera's shutter and gain. */
    private class Light(val iso: Int, val exposureNs: Long)

    private fun front(): Front {
        val manager = app.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val id = manager.cameraIdList.firstOrNull { manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) == CameraMetadata.LENS_FACING_FRONT }
            ?: throw Lost("this device has no front camera")
        val traits = manager.getCameraCharacteristics(id)
        val streams = traits.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: throw Lost("the front camera lists no picture sizes")
        // (A rate the camera holds: in a range it may drop within, it does so in a dim room, and every pose comes later.)
        val ranges = traits.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty().toList()
        val slowEnough = ranges.filter { it.upper <= mostFps }.ifEmpty { ranges }
        val fastest = slowEnough.maxOfOrNull { it.upper } ?: throw Lost("the front camera lists no frame rates")
        val fps = slowEnough.filter { it.lower == it.upper && it.upper >= minOf(30, fastest) }.ifEmpty { slowEnough }.maxWith(compareBy({ it.upper }, { it.lower }))
        val most = minOf(fps.upper, mostFps).toDouble()
        val sizes = streams.getOutputSizes(ImageFormat.YUV_420_888).orEmpty().toList()
        val formats = sizes.map {
            val frameNs = streams.getOutputMinFrameDuration(ImageFormat.YUV_420_888, it)
            HeadshotCamera.Format(it.width, it.height, if (frameNs == 0L) most else minOf(most, 1e9 / frameNs))
        }
        val camera = if (handheld) HeadshotCamera.Camera.WEBCAM else HeadshotCamera.Camera.PHONE
        val format = formats[HeadshotCamera.chooseFormat(formats, camera) ?: throw Lost("the front camera lists no picture sizes")]
        return Front(id, traits, streams, format.width, format.height, fps, (1e9 / format.fps).toLong(), fov(traits, format.width, format.height))
    }

    /** The shutter and gain held by hand, or null for a camera that has to do it itself. */
    private fun exposure(traits: CameraCharacteristics): HeadshotExposure? {
        val isos = traits.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)
        val times = traits.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)
        val modes = traits.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_MODES)
        if (isos == null || times == null || modes == null || CameraMetadata.CONTROL_AE_MODE_OFF !in modes) return null
        if (HeadshotExposure.LONGEST_NS !in times) return null
        val from = lit ?: Light(HeadshotExposure.FIRST_ISO, HeadshotExposure.LONGEST_NS)
        return HeadshotExposure(isos.lower, isos.upper, times.lower, from.iso, from.exposureNs)
    }

    private fun fov(traits: CameraCharacteristics, width: Int, height: Int): Double {
        val sensor = traits.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)
        val pixels = traits.get(CameraCharacteristics.SENSOR_INFO_PIXEL_ARRAY_SIZE)
        val active = traits.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)
        val focal = traits.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull()
        if (sensor == null || pixels == null || active == null || focal == null) return HeadshotTracker.DEFAULT_FOV_DEG
        val fov = HeadshotPicture.diagonalFov(
            focal.toDouble(), sensor.width.toDouble(), sensor.height.toDouble(),
            pixels.width, pixels.height, active.width(), active.height(), width, height,
        )
        // (A camera that gives a size or a focal length of 0.)
        return if (fov > 0 && fov < 180) fov else HeadshotTracker.DEFAULT_FOV_DEG
    }

    /**
     * The front camera followed, from [thread]'s start until [end] or a failure. `headshot-tracker`
     * ([thread]) opens the camera, loads the nets, reads each picture and closes everything at the
     * end. `headshot-camera` has the camera's and the sensor's callbacks. Only the newest picture
     * waits to be read. The run's own lock is never held while the session's is asked for.
     */
    private inner class Run(previous: Thread?) {
        val thread = Thread({ live(previous) }, "headshot-tracker")
        private val events = HandlerThread("headshot-camera")

        private val lock = ReentrantLock()
        private val changed = lock.newCondition()
        // All of these are read and written holding the run's lock.
        private var ended = false
        private var lost: Lost? = null
        private var waiting: Picture? = null
        private var device: CameraDevice? = null
        /** The camera has been asked for and has not answered: its answer is still to be heard, and the camera closed if it opened. */
        private var opening = false
        /** The rotation sensor's last reading (w, x, y, z). */
        private var tilt: FloatArray? = null
        /** Which way is up in the device's axes, by whichever sensor there is. */
        private var up: FloatArray? = null
        private var following = false
        private var recenter: HeadshotCentre.Reason? = null
        /** Configures the open camera, on the camera's thread; null until there is one to open. */
        private var camera: Configured? = null

        fun end() = lock.withLock {
            ended = true
            changed.signalAll()
            // (At once: another app may want the camera, and [thread] may be loading the nets.)
            camera?.close()
        }

        fun recenter(reason: HeadshotCentre.Reason): Boolean = lock.withLock {
            if (following) recenter = reason
            following
        }

        fun configureAgain() = lock.withLock { camera }?.again()

        private fun lose(why: String, taken: Boolean = false) = lock.withLock {
            if (lost == null) lost = Lost(why, taken)
            changed.signalAll()
        }

        private fun isEnded() = lock.withLock { ended }

        private fun live(previous: Thread?) {
            previous?.join()
            if (isEnded()) return
            Process.setThreadPriority(threadPriority)
            events.start()
            val sensors = app.getSystemService(Context.SENSOR_SERVICE) as SensorManager
            var pictures: ImageReader? = null
            try {
                val front = front()
                val handler = Handler(events.looper)
                val heading = senseTilt(sensors, handler) && !handheld
                // (Four: one being read, one waiting, and the two acquireLatestImage wants.)
                pictures = ImageReader.newInstance(front.width, front.height, ImageFormat.YUV_420_888, 4)
                hear(pictures, front, handler)
                val exposure = exposure(front.traits)
                val configured = Configured(front, pictures.surface, handler, exposure?.let { Light(it.iso, it.exposureNs) })
                if (lock.withLock { camera = configured; ended }) return
                open(front, handler, configured)
                follow(front, heading, exposure, configured)
            } catch (e: CameraAccessException) {
                when (e.reason) {
                    CameraAccessException.CAMERA_IN_USE, CameraAccessException.MAX_CAMERAS_IN_USE -> failed(this, IN_USE, taken = true)
                    CameraAccessException.CAMERA_DISABLED -> failed(this, DISABLED)
                    else -> failed(this, "the front camera wouldn't open (${e.message})")
                }
            } catch (e: Lost) {
                failed(this, e.message!!, e.taken)
            } catch (e: Exception) {
                failed(this, e.message ?: e.toString())
            } catch (e: LinkageError) {
                // (The package has libraries for ARM devices only.)
                failed(this, "head tracking's libraries did not load on this device (${e.message})")
            } finally {
                sensors.unregisterListener(tilted)
                val open = lock.withLock {
                    ended = true
                    following = false
                    waiting?.image?.close()
                    waiting = null
                    device
                }
                open?.close()
                pictures?.close()
                lock.withLock { if (!opening) events.quitSafely() }
            }
        }

        private val tilted = object : SensorEventListener {
            override fun onSensorChanged(event: SensorEvent) {
                if (event.sensor.type == Sensor.TYPE_ACCELEROMETER) return lock.withLock { up = event.values.copyOf(3) }
                val q = FloatArray(4)
                SensorManager.getQuaternionFromVector(q, event.values)
                lock.withLock {
                    tilt = q
                    up = HeadshotStanding.up(q)
                }
            }

            override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {}
        }

        /** Whether the sensor is gyro-fused, so that its heading can be trusted. With no sensor the device is taken as upright. */
        private fun senseTilt(sensors: SensorManager, handler: Handler): Boolean {
            val fused = sensors.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR) ?: sensors.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
            // (The accelerometer only tells which way up the device is.)
            val sensor = fused ?: sensors.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR) ?: sensors.getDefaultSensor(Sensor.TYPE_ACCELEROMETER) ?: return false
            sensors.registerListener(tilted, sensor, SensorManager.SENSOR_DELAY_GAME, handler)
            return fused != null
        }

        private fun hear(pictures: ImageReader, front: Front, handler: Handler) {
            // (Else its pictures are stamped on another clock than the tracker's: when one came is the nearest there is.)
            val stamped = front.traits.get(CameraCharacteristics.SENSOR_INFO_TIMESTAMP_SOURCE) == CameraMetadata.SENSOR_INFO_TIMESTAMP_SOURCE_REALTIME
            pictures.setOnImageAvailableListener({
                lock.withLock {
                    if (ended) return@withLock
                    val image = it.acquireLatestImage() ?: return@withLock
                    waiting?.image?.close()
                    waiting = Picture(image, if (stamped) image.timestamp else SystemClock.elapsedRealtimeNanos())
                    changed.signalAll()
                }
            }, handler)
        }

        /** The open camera's outputs and settings. All but [again], [set] and [close] run on the camera's thread. */
        private inner class Configured(private val front: Front, private val pictures: Surface, private val handler: Handler, @Volatile private var light: Light?) {
            private var device: CameraDevice? = null
            private var session: CameraCaptureSession? = null
            /** The preview last configured for, which [session] shows once it is there. */
            private var shown: Shown? = null
            /** A preview the camera could not run beside the tracker's pictures: it goes without. */
            private var refused: Shown? = null

            fun opened(camera: CameraDevice) {
                device = camera
                shown = wanted()
                configure(camera)
            }

            private fun wanted() = this@HeadshotSession.lock.withLock { preview }

            private fun outputs() = listOfNotNull(pictures, shown?.takeIf { it !== refused }?.surface)

            fun again() {
                handler.post {
                    val wanted = wanted()
                    val camera = device
                    if (camera != null && wanted !== shown) {
                        shown = wanted
                        configure(camera)
                    }
                }
            }

            fun close() {
                handler.post { device?.close() }
            }

            /** Null for the camera's own exposure. */
            fun set(to: Light?) {
                light = to
                handler.post { session?.let(::repeat) }
            }

            private fun configure(camera: CameraDevice) {
                if (isEnded()) return
                val showing = shown
                session = null
                val heard = object : CameraCaptureSession.StateCallback() {
                    // (One whose preview has changed since is closed by the next.)
                    override fun onConfigured(configured: CameraCaptureSession) {
                        if (shown !== showing || isEnded()) return
                        session = configured
                        repeat(configured)
                    }

                    override fun onConfigureFailed(configured: CameraCaptureSession) {
                        if (shown !== showing || showing == null || refused === showing) return unusable(showing, null)
                        refused = showing
                        configure(camera)
                    }
                }
                try {
                    camera.createCaptureSession(SessionConfiguration(SessionConfiguration.SESSION_REGULAR, outputs().map { OutputConfiguration(it) }, { handler.post(it) }, heard))
                } catch (e: Exception) {
                    unusable(showing, e)
                }
            }

            private fun unusable(tried: Shown?, why: Exception?) {
                // (A preview destroyed meanwhile: the change to the next has been posted or made.)
                if (wanted() !== tried) return
                lose("the front camera wouldn't start" + (why?.let { " (${it.message})" } ?: ""))
            }

            private fun repeat(session: CameraCaptureSession) {
                try {
                    val request = session.device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                    outputs().forEach(request::addTarget)
                    request.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, front.fps)
                    // (Steadied pictures are shifted and warped, which the tracker would take for the head's moving.)
                    request.set(CaptureRequest.CONTROL_VIDEO_STABILIZATION_MODE, CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_OFF)
                    light?.let {
                        request.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_OFF)
                        request.set(CaptureRequest.SENSOR_EXPOSURE_TIME, it.exposureNs)
                        request.set(CaptureRequest.SENSOR_SENSITIVITY, it.iso)
                        request.set(CaptureRequest.SENSOR_FRAME_DURATION, front.frameNs)
                    }
                    session.setRepeatingRequest(request.build(), null, handler)
                } catch (e: Exception) {
                    unusable(shown, e)
                }
            }
        }

        // (The permission was there when the run began; one taken away since is a SecurityException, told as any failure.)
        @SuppressLint("MissingPermission")
        private fun open(front: Front, handler: Handler, configured: Configured) {
            val opened = object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    if (lock.withLock { answered(); if (!ended) device = camera; ended }) return camera.close()
                    configured.opened(camera)
                }

                override fun onDisconnected(camera: CameraDevice) = gone(camera, "another app took the camera", taken = true)

                override fun onError(camera: CameraDevice, error: Int) = when (error) {
                    ERROR_CAMERA_IN_USE, ERROR_MAX_CAMERAS_IN_USE -> gone(camera, IN_USE, taken = true)
                    ERROR_CAMERA_DISABLED -> gone(camera, DISABLED)
                    else -> gone(camera, "the camera stopped working (error $error)")
                }
            }
            lock.withLock { opening = true }
            try {
                (app.getSystemService(Context.CAMERA_SERVICE) as CameraManager).openCamera(front.id, { handler.post(it) }, opened)
            } catch (e: Exception) {
                lock.withLock { opening = false }
                throw e
            }
        }

        private fun gone(camera: CameraDevice, why: String, taken: Boolean = false) {
            lock.withLock { answered() }
            camera.close()
            lose(why, taken)
        }

        /** Holding the lock: the camera has answered, and a run that ended meanwhile needs its callbacks no longer. */
        private fun answered() {
            if (opening && ended) events.quitSafely()
            opening = false
        }

        /** The next picture, or null once the run is ended. */
        private fun next(): Picture? = lock.withLock {
            var left = TimeUnit.SECONDS.toNanos(NO_PICTURE_S)
            while (!ended) {
                lost?.let { throw it }
                val picture = waiting
                if (picture != null) {
                    waiting = null
                    return picture
                }
                if (left <= 0) throw Lost("the camera gives no pictures")
                left = changed.awaitNanos(left)
            }
            null
        }

        private fun follow(front: Front, heading: Boolean, exposure: HeadshotExposure?, configured: Configured) {
            val display = (app.getSystemService(Context.DISPLAY_SERVICE) as DisplayManager).getDisplay(Display.DEFAULT_DISPLAY)
            val standing = if (handheld) null else {
                val before = stood?.takeIf { SystemClock.elapsedRealtimeNanos() - it.second < STOOD_NS }?.first
                HeadshotStanding(before ?: (display.rotation * 90))
            }
            var head: Head? = null
            var loading: FutureTask<HeadshotTracker>? = null
            var started = false
            var count = 0
            try {
                while (true) {
                    val wanted = tracks
                    if (!wanted) {
                        head?.close()
                        head = null
                    } else if (head == null && loading == null) {
                        // (While the camera opens, and with the pictures still going to [frames].)
                        loading = FutureTask { HeadshotTracker.open(models(app), front.fovDeg) }.also { Thread(it, "headshot-load").start() }
                    }
                    if (loading?.isDone == true) {
                        val tracker = loaded(loading)
                        loading = null
                        if (wanted) head = Head(front, heading, tracker) else tracker.close()
                    }
                    val picture = next() ?: return
                    val takenUpNs = SystemClock.elapsedRealtimeNanos()
                    picture.image.use { image ->
                        if (!started && (head != null || !wanted)) {
                            started = true
                            from(this) { state = State.STARTED }
                        }
                        val luma = image.planes[0]
                        if (exposure != null && count++ % LIGHT_EVERY == 0 && exposure.take(HeadshotExposure.brightness(luma.buffer, luma.rowStride, front.width, front.height))) {
                            configured.set(if (exposure.own) null else Light(exposure.iso, exposure.exposureNs).also { lit = it })
                        }
                        val displayDeg = if (standing == null) display.rotation * 90 else { // (Surface.ROTATION_0 to ROTATION_270 are 0 to 3.)
                            val angle = lock.withLock { up }?.let(HeadshotStanding::angle)
                            standing.take(angle, takenUpNs).also { stood = it to takenUpNs }
                        }
                        val turn = HeadshotPicture.frontTurn(front.sensorDeg, displayDeg)
                        val frame = head?.read(picture, turn, displayDeg, takenUpNs)
                            ?: Frame(image, turn, displayDeg, picture.captureNs, takenUpNs, null, null, null, HeadshotCentre.Taken.No, null)
                        frames?.invoke(frame)
                    }
                }
            } finally {
                head?.close()
                // (The camera is closed first when the run was ended: [end] does that.)
                loading?.let { runCatching { it.get() }.getOrNull()?.close() }
            }
        }

        private fun loaded(loading: FutureTask<HeadshotTracker>): HeadshotTracker = try {
            loading.get()
        } catch (e: ExecutionException) {
            throw e.cause!!
        }

        /** The tracker, its centre and the poses drawn from them, while [tracks]. */
        private inner class Head(private val front: Front, private val heading: Boolean, private val tracker: HeadshotTracker) : AutoCloseable {
            private val centre = HeadshotCentre()
            private val fill = HeadshotFill()
            private val upright = HeadshotPicture.Upright(front.width, front.height)
            private var smoothed: HeadshotTracker.Smoothing? = null
            private var wasDeg: Int? = null
            private var centred = false

            init {
                try {
                    tracker.setPoseReads(poseReads)
                } catch (e: Exception) {
                    close()
                    throw e
                }
                // (The centre the view waits for is the first still head.)
                centre.setSessionStartRecenter(false)
                centre.sessionReset()
                centre.request(HeadshotCentre.Reason.TRACKING_START)
                from(this@Run) { this@HeadshotSession.fill = fill }
                lock.withLock { following = true }
            }

            fun read(picture: Picture, turn: Int, displayDeg: Int, takenUpNs: Long): Frame {
                val luma = picture.image.planes[0]
                upright.turn(luma.buffer, luma.rowStride, turn)
                smoothing.let {
                    if (it != smoothed) tracker.setSmoothing(it)
                    smoothed = it
                }
                if (wasDeg != null && wasDeg != displayDeg) {
                    tracker.restart()
                    if (centred) centre.request(HeadshotCentre.Reason.ROTATION)
                }
                wasDeg = displayDeg
                val (askedFor, held) = lock.withLock { (recenter to tilt).also { recenter = null } }
                askedFor?.let(centre::request)
                val sideways = turn % 180 != 0
                val read = tracker.frame(upright.luma, if (sideways) front.height else front.width, if (sideways) front.width else front.height, picture.captureNs)
                var level: HeadshotTracker.Pose? = null
                var pose: HeadshotTracker.Pose? = null
                var taken: HeadshotCentre.Taken = HeadshotCentre.Taken.No
                if (read is HeadshotTracker.Read.Tracked) {
                    held?.let { centre.setSensor(it[0].toDouble(), it[1].toDouble(), it[2].toDouble(), it[3].toDouble(), displayDeg, heading) }
                    val step = centre.step(read.pose, displayDeg)
                    taken = step.taken
                    level = step.pose
                    if (taken != HeadshotCentre.Taken.No) tracker.restartSmoothing()
                    // (The first picture's centre is only HeadshotCentre's own beginning: the view waits for the first still head.)
                    centred = centred || taken is HeadshotCentre.Taken.For
                    pose = tracker.smooth(step.pose)
                    if (centred && pose != null) fill.take(pose, taken is HeadshotCentre.Taken.For)
                } else if (read == HeadshotTracker.Read.NoPose) {
                    fill.lost()
                }
                val waitingFor = centre.pending()
                from(this@Run) {
                    if (read != HeadshotTracker.Read.Shed) tracking = read is HeadshotTracker.Read.Tracked
                    lockOn = centre.lockOn()
                    prompt = when (waitingFor) {
                        null -> Prompt.NONE
                        HeadshotCentre.Reason.ROTATION, HeadshotCentre.Reason.DEVICE_MOVED -> Prompt.DEVICE_MOVED
                        else -> Prompt.LOOK_AND_KEEP_STILL
                    }
                }
                return Frame(picture.image, turn, displayDeg, picture.captureNs, takenUpNs, read, level, pose, taken, tracker)
            }

            override fun close() {
                lock.withLock {
                    following = false
                    recenter = null
                }
                from(this@Run) {
                    this@HeadshotSession.fill = null
                    tracking = false
                    prompt = Prompt.NONE
                    lockOn = 0.0
                }
                fill.close()
                centre.close()
                tracker.close()
            }
        }
    }

    companion object {
        /** The light is judged on every this many pictures: a change of gain has then shown. */
        private const val LIGHT_EVERY = 15
        /** How long a closed camera's [HeadshotStanding] is still good for. */
        private const val STOOD_NS = 5_000_000_000L
        /** An open camera that gives no picture for this long has failed. */
        private const val NO_PICTURE_S = 10L
        private const val IN_USE = "another app is using the camera"
        private const val DISABLED = "the device isn't letting the app use the camera"

        /**
         * The folder to open [HeadshotTracker] with: the models in the app's assets (under
         * headshot/, as [HeadshotTracker.MODELS] names them) copied out to files, again after each
         * update of the app.
         */
        @Synchronized // (An activity made again can start a second session while the first still copies.)
        fun models(context: Context): File {
            val to = File(context.noBackupFilesDir, "headshot-models")
            val stamp = File(to, "copied")
            val now = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime.toString()
            if (stamp.isFile && stamp.readText() == now) return to
            to.deleteRecursively()
            for (name in HeadshotTracker.MODELS) {
                val file = File(to, name)
                file.parentFile!!.mkdirs()
                context.assets.open(name).use { from -> file.outputStream().use { from.copyTo(it) } }
            }
            stamp.writeText(now)
            return to
        }
    }
}
