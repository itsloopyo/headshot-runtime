// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// The smallest whole use of headshot_engine: loads the nets, lists the cameras, then opens one and
// prints the head's pose for a few seconds once the tracker has locked on, polling as a game would once a frame.
//
//     example <models folder> [seconds]
//
// seconds is 10 unless given; 0 lists the cameras and opens none. Build it against include/, link
// bin/<platform>'s headshot_engine, and run it with headshot_engine's and ONNX Runtime's libraries
// beside the program.

#ifndef _WIN32
#define _POSIX_C_SOURCE 199309L // nanosleep
#endif

#include <stdio.h>
#include <stdlib.h>

#include "headshot_engine.h"

#ifdef _WIN32
#include <windows.h>
static void wait_a_frame(void) { Sleep(16); }
#else
#include <time.h>
static void wait_a_frame(void) {
    struct timespec t = { 0, 16000000 };
    nanosleep(&t, NULL);
}
#endif

static int usage(void) {
    fprintf(stderr, "usage: example <models folder> [seconds]\n");
    return 2;
}

int main(int argc, char **argv) {
    if (argc < 2 || argc > 3) return usage();
    long seconds = 10;
    if (argc == 3) {
        char *rest;
        seconds = strtol(argv[2], &rest, 10);
        if (rest == argv[2] || *rest != '\0' || seconds < 0 || seconds > 3600) return usage();
    }
    char text[512];

    if (headshot_engine_abi_version() != HEADSHOT_ENGINE_ABI_VERSION) {
        fprintf(stderr, "this headshot_engine is ABI %u, and the header is ABI %d\n",
                headshot_engine_abi_version(), HEADSHOT_ENGINE_ABI_VERSION);
        return 1;
    }
    headshot_engine_version(text, sizeof text);
    printf("headshot_engine %s\n", text);

    headshot_config config = { .size = sizeof config };
    // UTF-8, as every string is. On Windows main's argv is in the system's code page, which is the
    // same thing for an ASCII path only: a game converts its own wide path.
    config.models_dir = argv[1];
    // onnxruntime_path stays NULL: the one beside headshot_engine.
    headshot_session *session;
    if (headshot_session_new(&config, &session) != HEADSHOT_OK) {
        headshot_engine_last_error(text, sizeof text);
        fprintf(stderr, "no session: %s\n", text);
        return 1;
    }
    headshot_session_list_cameras(session);
    // NULL is the system's choice of camera. Asked while the nets load, it opens once they have.
    if (seconds > 0 && headshot_session_start(session, NULL) != HEADSHOT_OK) {
        headshot_engine_last_error(text, sizeof text);
        fprintf(stderr, "tracking could not be started: %s\n", text);
        headshot_session_free(session);
        return 1;
    }

    int failed = 0, listed = 0, loaded = 0, shown = -1;
    int64_t end = 0;
    while (!failed) {
        headshot_event event = { .size = sizeof event };
        while (headshot_session_next_event(session, &event, text, sizeof text) == 1) {
            switch (event.type) {
            case HEADSHOT_EVENT_READY:
                loaded = 1;
                printf("the nets are loaded\n");
                break;
            case HEADSHOT_EVENT_CAMERAS: {
                // A listing that failed has a message, and a count of 0.
                if (event.message_len > 0) printf("the cameras could not be listed: %s\n", text);
                int count = headshot_session_camera_count(session);
                for (int i = 0; i < count; i++) {
                    char id[512], name[256];
                    if (headshot_session_camera_at(session, (uint32_t)i, id, sizeof id, name, sizeof name) == HEADSHOT_OK)
                        printf("camera %d: %s\n", i, name);
                }
                listed = 1;
                break;
            }
            case HEADSHOT_EVENT_STARTED:
                printf("opened %s, %ux%u at %.0f frames a second\n", text, event.width, event.height, event.fps);
                // (It comes again when the camera opens after an OpenTrack sender has gone quiet.)
                if (end == 0) end = headshot_engine_now_ns() + (int64_t)seconds * 1000000000;
                break;
            case HEADSHOT_EVENT_START_FAILED:
            case HEADSHOT_EVENT_ENDED:
            case HEADSHOT_EVENT_FAILED:
                printf("stopped: %s\n", text);
                failed = 1;
                break;
            case HEADSHOT_EVENT_CENTRE_TAKEN:
                printf("centre taken\n");
                break;
            case HEADSHOT_EVENT_SOURCE:
                printf("the poses now come from %s: %s\n",
                       event.count == HEADSHOT_SOURCE_WEBCAM ? "the camera" : "an OpenTrack sender", text);
                break;
            case HEADSHOT_EVENT_ERROR:
                printf("could not: %s\n", text);
                break;
            default:
                break;
            }
        }
        if (seconds == 0 && loaded && listed) break;
        if (end != 0 && headshot_engine_now_ns() >= end) break;

        // Until there is a centre, the game says "Hold still and look at the dot", and leaves the view alone.
        headshot_poll now = { .size = sizeof now };
        if (headshot_session_poll(session, &now) != HEADSHOT_OK || now.state != HEADSHOT_STATE_STARTED) {
            wait_a_frame();
            continue;
        }
        if (now.lock_on < 1) {
            int tenths = now.tracking ? (int)(now.lock_on * 10) : -2;
            if (tenths != shown && tenths == -2) printf("looking for your face: make sure the camera can see you\n");
            else if (tenths != shown) printf("hold still and look at the screen: %d%%\n", tenths * 10);
            shown = tenths;
            wait_a_frame();
            continue;
        }

        headshot_pose pose = { .size = sizeof pose };
        if (headshot_session_pose_at(session, headshot_engine_now_ns(), &pose) == 1)
            printf("yaw %6.1f  pitch %6.1f  roll %6.1f  x %6.1f  y %6.1f  z %6.1f\n",
                   pose.yaw, pose.pitch, pose.roll, pose.x, pose.y, pose.z);
        wait_a_frame();
    }

    headshot_poll poll = { .size = sizeof poll };
    if (seconds > 0 && headshot_session_poll(session, &poll) == HEADSHOT_OK)
        printf("read %llu frames, which gave %llu poses\n",
               (unsigned long long)poll.frames_read, (unsigned long long)poll.poses);

    headshot_session_free(session); // and never unload the library after
    return failed;
}
