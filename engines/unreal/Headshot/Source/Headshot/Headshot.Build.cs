// SPDX-License-Identifier: LicenseRef-Headshot-Runtime
// Copyright (c) 2026 itsloopyo

using System.IO;
using UnrealBuildTool;

public class Headshot : ModuleRules
{
	public Headshot(ReadOnlyTargetRules Target) : base(Target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;
		PublicDependencyModuleNames.AddRange(new string[] { "Core", "CoreUObject", "Engine" });
		PrivateDependencyModuleNames.AddRange(new string[] { "Projects", "HeadMountedDisplay", "Json", "Slate", "SlateCore" });

		// headshot_engine and ONNX Runtime, loaded by full path at run time (never linked, so that a missing library
		// leaves the game running without tracking), and the models, all staged as loose files beside the plugin.
		string folder = null;
		string[] libraries = null;
		if (Target.Platform == UnrealTargetPlatform.Win64)
		{
			folder = "Win64";
			libraries = new string[] { "headshot_engine.dll", "onnxruntime.dll" };
		}
		else if (Target.Platform == UnrealTargetPlatform.Mac)
		{
			folder = "Mac";
			libraries = new string[] { "libheadshot_engine.dylib", "libonnxruntime.dylib" };
		}
		else if (Target.Platform == UnrealTargetPlatform.Linux)
		{
			folder = "Linux";
			libraries = new string[] { "libheadshot_engine.so", "libonnxruntime.so" };
		}
		if (folder != null)
		{
			foreach (string library in libraries)
				RuntimeDependencies.Add(Path.Combine("$(PluginDir)", "Binaries", "ThirdParty", "Headshot", folder, library), StagedFileType.NonUFS);
		}
		// (Each file by name: the plugin's build puts them there, and a folder missing is a build that was not run.)
		foreach (string staged in new string[] { "Models", "Licenses" })
		{
			string folderPath = Path.Combine(PluginDirectory, staged);
			if (!Directory.Exists(folderPath))
				throw new BuildException("{0} is missing: pixi run -e native unreal-plugin stages it", folderPath);
			foreach (string file in Directory.GetFiles(folderPath, "*", SearchOption.AllDirectories))
				RuntimeDependencies.Add(Path.Combine("$(PluginDir)", Path.GetRelativePath(PluginDirectory, file)), StagedFileType.NonUFS);
		}
	}
}
