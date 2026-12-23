// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

#include "HeadshotLibrary.h"

#include "HAL/PlatformProcess.h"
#include "Interfaces/IPluginManager.h"
#include "Misc/Paths.h"

namespace
{
#if PLATFORM_WINDOWS
const TCHAR* const Platform = TEXT("Win64");
const TCHAR* const Engine = TEXT("headshot_engine.dll");
#elif PLATFORM_MAC
const TCHAR* const Platform = TEXT("Mac");
const TCHAR* const Engine = TEXT("libheadshot_engine.dylib");
#else
const TCHAR* const Platform = TEXT("Linux");
const TCHAR* const Engine = TEXT("libheadshot_engine.so");
#endif

FString PluginFolder()
{
	return FPaths::ConvertRelativePathToFull(IPluginManager::Get().FindPlugin(TEXT("Headshot"))->GetBaseDir());
}

struct FLoaded
{
	FHeadshotLibrary Library;
	bool bLoaded = false;
	FString Why;
};

FLoaded Load()
{
	FLoaded Loaded;
	const FString Path = FPaths::Combine(FHeadshotLibrary::LibraryFolder(), Engine);
	if (!FPaths::FileExists(Path))
	{
		Loaded.Why = FString::Printf(TEXT("%s is missing: the plugin has no library for this platform"), *Path);
		return Loaded;
	}
	void* Handle = FPlatformProcess::GetDllHandle(*Path);
	if (!Handle)
	{
		Loaded.Why = FString::Printf(TEXT("%s did not load"), *Path);
		return Loaded;
	}
	FString Missing;
	auto Take = [&](auto& Function, const TCHAR* Name)
	{
		void* Found = FPlatformProcess::GetDllExport(Handle, Name);
		if (!Found && Missing.IsEmpty()) Missing = Name;
		Function = reinterpret_cast<std::remove_reference_t<decltype(Function)>>(Found);
	};
	FHeadshotLibrary& L = Loaded.Library;
	Take(L.abi_version, TEXT("headshot_engine_abi_version"));
	Take(L.version, TEXT("headshot_engine_version"));
	Take(L.now_ns, TEXT("headshot_engine_now_ns"));
	Take(L.last_error, TEXT("headshot_engine_last_error"));
	Take(L.session_new, TEXT("headshot_session_new"));
	Take(L.session_free, TEXT("headshot_session_free"));
	Take(L.session_poll, TEXT("headshot_session_poll"));
	Take(L.session_pose_at, TEXT("headshot_session_pose_at"));
	Take(L.session_next_event, TEXT("headshot_session_next_event"));
	Take(L.session_list_cameras, TEXT("headshot_session_list_cameras"));
	Take(L.session_camera_count, TEXT("headshot_session_camera_count"));
	Take(L.session_camera_at, TEXT("headshot_session_camera_at"));
	Take(L.session_camera, TEXT("headshot_session_camera"));
	Take(L.session_start, TEXT("headshot_session_start"));
	Take(L.session_stop, TEXT("headshot_session_stop"));
	Take(L.session_push_frame, TEXT("headshot_session_push_frame"));
	Take(L.session_recenter, TEXT("headshot_session_recenter"));
	Take(L.session_set_fov, TEXT("headshot_session_set_fov"));
	Take(L.session_set_smoothing, TEXT("headshot_session_set_smoothing"));
	Take(L.session_set_centre, TEXT("headshot_session_set_centre"));
	Take(L.session_kept, TEXT("headshot_session_kept"));
	Take(L.session_set_opentrack_port, TEXT("headshot_session_set_opentrack_port"));
	Take(L.session_set_opentrack_local_only, TEXT("headshot_session_set_opentrack_local_only"));
	Take(L.session_source, TEXT("headshot_session_source"));
	Take(L.session_set_response, TEXT("headshot_session_set_response"));
	Take(L.session_set_response_preset, TEXT("headshot_session_set_response_preset"));
	Take(L.session_set_opentrack_response, TEXT("headshot_session_set_opentrack_response"));
	if (!Missing.IsEmpty())
	{
		Loaded.Why = FString::Printf(TEXT("%s has no function %s: it is not the library this plugin was built for"), *Path, *Missing);
		return Loaded;
	}
	const uint32_t Abi = L.abi_version();
	if (Abi != HEADSHOT_ENGINE_ABI_VERSION)
	{
		Loaded.Why = FString::Printf(TEXT("%s has ABI version %u, but this plugin was built for %d"), *Path, Abi, HEADSHOT_ENGINE_ABI_VERSION);
		return Loaded;
	}
	Loaded.bLoaded = true;
	return Loaded;
}
}

const FHeadshotLibrary* FHeadshotLibrary::Get(FString& OutWhy)
{
	static const FLoaded Loaded = Load();
	OutWhy = Loaded.Why;
	return Loaded.bLoaded ? &Loaded.Library : nullptr;
}

FString FHeadshotLibrary::LibraryFolder()
{
	return FPaths::Combine(PluginFolder(), TEXT("Binaries"), TEXT("ThirdParty"), TEXT("Headshot"), Platform);
}

FString FHeadshotLibrary::ModelsFolder()
{
	return FPaths::Combine(PluginFolder(), TEXT("Models"));
}

FString FHeadshotLibrary::LastError() const
{
	char Buffer[1024];
	last_error(Buffer, sizeof Buffer);
	return UTF8_TO_TCHAR(Buffer);
}
