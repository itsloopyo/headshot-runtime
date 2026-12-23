# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# The Godot addon's GDExtension: HeadshotSession, the C API (crates/headshot-engine) for GDScript.
# tools/godot_addon.py configures it with GODOT_CPP_DIR, the pinned godot-cpp it fetched, and
# copies what it builds into project/addons/headshot/bin.

cmake_minimum_required(VERSION 3.13)
project(headshot_godot LANGUAGES CXX)

set(GODOT_CPP_DIR "" CACHE PATH "godot-cpp's source")
if(GODOT_CPP_DIR STREQUAL "")
    message(FATAL_ERROR "GODOT_CPP_DIR names no godot-cpp: build through tools/godot_addon.py")
endif()
# The C++ runtime linked in, on Windows as godot-cpp's own SCons build does: Godot does not ship the
# Visual C++ runtime, and an extension that needs it does not load where it is missing. (Set before
# godot-cpp is added, so it builds the same way; its own /MD is changed after.)
if(MSVC)
    foreach(flags CMAKE_CXX_FLAGS CMAKE_CXX_FLAGS_DEBUG CMAKE_CXX_FLAGS_RELEASE CMAKE_CXX_FLAGS_RELWITHDEBINFO CMAKE_CXX_FLAGS_MINSIZEREL)
        string(REPLACE "/MD" "/MT" ${flags} "${${flags}}")
    endforeach()
endif()
add_subdirectory(${GODOT_CPP_DIR} godot-cpp EXCLUDE_FROM_ALL)
if(MSVC)
    get_target_property(godot_flags godot-cpp COMPILE_FLAGS)
    string(REPLACE "/MD" "/MT" godot_flags "${godot_flags}")
    set_target_properties(godot-cpp PROPERTIES COMPILE_FLAGS "${godot_flags}")
endif()

add_library(headshot_godot SHARED src/register_types.cpp src/headshot_session.cpp src/engine_api.cpp)
target_include_directories(headshot_godot PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../../crates/headshot-engine/include)
target_compile_features(headshot_godot PRIVATE cxx_std_17)
target_link_libraries(headshot_godot PRIVATE godot::cpp)
# (Only the entry point is exported, so this extension's copy of godot-cpp never meets another's.)
set_target_properties(headshot_godot godot-cpp PROPERTIES CXX_VISIBILITY_PRESET hidden VISIBILITY_INLINES_HIDDEN ON)
if(NOT WIN32)
    target_link_libraries(headshot_godot PRIVATE ${CMAKE_DL_LIBS})
endif()
