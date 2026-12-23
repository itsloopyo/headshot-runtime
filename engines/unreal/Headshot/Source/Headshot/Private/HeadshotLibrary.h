// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

// headshot_engine's functions, from the library staged beside the plugin, loaded by full path when
// first needed. Loaded at run time rather than linked, so that a missing or wrong library leaves the
// game running and saying why.

#pragma once

#include "CoreMinimal.h"
#include "headshot_engine.h"

struct FHeadshotLibrary
{
	uint32_t (*abi_version)(void);
	size_t (*version)(char*, size_t);
	int64_t (*now_ns)(void);
	size_t (*last_error)(char*, size_t);
	int32_t (*session_new)(const headshot_config*, headshot_session**);
	void (*session_free)(headshot_session*);
	int32_t (*session_poll)(headshot_session*, headshot_poll*);
	int32_t (*session_pose_at)(headshot_session*, int64_t, headshot_pose*);
	int32_t (*session_next_event)(headshot_session*, headshot_event*, char*, size_t);
	int32_t (*session_list_cameras)(headshot_session*);
	int32_t (*session_camera_count)(headshot_session*);
	int32_t (*session_camera_at)(headshot_session*, uint32_t, char*, size_t, char*, size_t);
	int32_t (*session_camera)(headshot_session*, char*, size_t, char*, size_t);
	int32_t (*session_start)(headshot_session*, const char*);
	int32_t (*session_stop)(headshot_session*);
	int32_t (*session_push_frame)(headshot_session*, const uint8_t*, size_t, uint32_t, uint32_t, int64_t);
	int32_t (*session_recenter)(headshot_session*);
	int32_t (*session_set_fov)(headshot_session*, double);
	int32_t (*session_set_smoothing)(headshot_session*, const char*, double, double, double, const char*);
	int32_t (*session_set_centre)(headshot_session*, const char*);
	int32_t (*session_kept)(headshot_session*, char*, size_t);
	int32_t (*session_set_opentrack_port)(headshot_session*, int32_t);
	int32_t (*session_set_opentrack_local_only)(headshot_session*, int32_t);
	int32_t (*session_source)(headshot_session*);
	int32_t (*session_set_response)(headshot_session*, int32_t, double, int32_t, const double*, uint32_t, const double*, uint32_t);
	int32_t (*session_set_response_preset)(headshot_session*, const char*);
	int32_t (*session_set_opentrack_response)(headshot_session*, int32_t);

	// The functions, loaded the first time; null with why in OutWhy when they cannot be (the library
	// missing, a function missing, or another ABI than this plugin was built for). The answer is kept: a
	// library that did not load is not tried again, and one that did is never unloaded, since a
	// session's threads may still run in it.
	static const FHeadshotLibrary* Get(FString& OutWhy);

	// The folder headshot_engine and ONNX Runtime are staged in, and the models' folder.
	static FString LibraryFolder();
	static FString ModelsFolder();

	// The message for the last call into the library that failed on this thread.
	FString LastError() const;
};
