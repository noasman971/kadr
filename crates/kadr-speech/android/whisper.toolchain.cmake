# CMake toolchain for whisper.cpp in Kadr's Android builds (decision record 0125).
#
# `whisper-rs-sys` builds whisper.cpp with CMake through the `cmake` crate. Builds for
# Android name this file in `CMAKE_TOOLCHAIN_FILE_<Rust target>` (for example
# `CMAKE_TOOLCHAIN_FILE_aarch64_linux_android`), which only that crate reads, so the
# computer's own CMake builds never see it. It does what `whisper-rs-sys` cannot be
# told from outside:
#
# - The NDK's toolchain file needs `ANDROID_ABI`, and `whisper-rs-sys` passes on only
#   `CMAKE_*`, `GGML_*` and `WHISPER_*` variables: this file takes the ABI from the
#   Rust target cargo is building (`CARGO_CFG_TARGET_ARCH`, in the environment of the
#   build script that runs CMake), then hands over to the NDK's own file.
# - `whisper-rs-sys` adds MSVC's `/utf-8` flag whenever the computer building runs
#   Windows, which the NDK's clang refuses: it is removed here.
# - whisper.cpp's processor features are chosen here, never the building computer's
#   (`-march=native`): see the decision record.
#
# The NDK is the one cargo-ndk uses (`CARGO_NDK_SYSROOT_PATH`), or the one named by
# `ANDROID_NDK_HOME`, `ANDROID_NDK_ROOT` or `NDK_HOME` (Tauri's CLI).

# CMake may read a toolchain file more than once in the same scope; the NDK's own
# file guards itself the same way, and a second pass here would undo its flags.
if(KADR_WHISPER_TOOLCHAIN_INCLUDED)
  return()
endif()
set(KADR_WHISPER_TOOLCHAIN_INCLUDED true)

if(DEFINED ENV{CARGO_NDK_SYSROOT_PATH})
  # <NDK>/toolchains/llvm/prebuilt/<host>/sysroot
  get_filename_component(_kadr_ndk "$ENV{CARGO_NDK_SYSROOT_PATH}/../../../../.." ABSOLUTE)
elseif(DEFINED ENV{ANDROID_NDK_HOME})
  set(_kadr_ndk "$ENV{ANDROID_NDK_HOME}")
elseif(DEFINED ENV{ANDROID_NDK_ROOT})
  set(_kadr_ndk "$ENV{ANDROID_NDK_ROOT}")
elseif(DEFINED ENV{NDK_HOME})
  set(_kadr_ndk "$ENV{NDK_HOME}")
else()
  message(FATAL_ERROR "Kadr: no Android NDK found for whisper.cpp: build with cargo-ndk, or set ANDROID_NDK_HOME (docs/android.md).")
endif()
file(TO_CMAKE_PATH "${_kadr_ndk}" _kadr_ndk)

set(_kadr_arch "$ENV{CARGO_CFG_TARGET_ARCH}")
if(_kadr_arch STREQUAL "aarch64")
  set(ANDROID_ABI arm64-v8a)
elseif(_kadr_arch STREQUAL "x86_64")
  set(ANDROID_ABI x86_64)
else()
  message(FATAL_ERROR "Kadr: whisper.cpp is built for arm64-v8a and x86_64 only, not for '${_kadr_arch}'.")
endif()

# The oldest Android Kadr supports (decision record 0041).
set(ANDROID_PLATFORM android-28)
# `whisper-rs-sys` links the shared C++ runtime on Android: the app ships the NDK's
# libc++_shared.so next to its own library.
set(ANDROID_STL c++_shared)

# Processor features (decision record 0125). Cache entries, so that whisper.cpp's own
# `option()` and `set(... CACHE ...)` keep them; a value given on the command line
# (a `GGML_*` environment variable) still wins.
set(GGML_NATIVE OFF CACHE BOOL "Kadr: never the building computer's processor")
if(ANDROID_ABI STREQUAL "arm64-v8a")
  # ARMv8.2 with the dot product and half-precision arithmetic: Cortex-A55 and A75
  # cores and newer (most phones since 2018). Kadr refuses speech recognition on older ones
  # before whisper.cpp runs (kadr-speech, `missing_processor_features`).
  set(GGML_CPU_ARM_ARCH "armv8.2-a+dotprod+fp16" CACHE STRING "Kadr: Cortex-A55 and A75 cores and newer")
else()
  # Android's x86_64 ABI guarantees SSE4.2 and POPCNT, nothing more (the emulator).
  set(GGML_SSE42 ON CACHE BOOL "Kadr: Android x86_64 baseline")
endif()

# MSVC's /utf-8, added by whisper-rs-sys on a Windows computer: the NDK's clang
# reads it as a file name.
foreach(_kadr_flags_variable CMAKE_C_FLAGS CMAKE_CXX_FLAGS)
  if(DEFINED ${_kadr_flags_variable})
    string(REPLACE "/utf-8" "" _kadr_flags "${${_kadr_flags_variable}}")
    set(${_kadr_flags_variable} "${_kadr_flags}" CACHE STRING "" FORCE)
    set(${_kadr_flags_variable} "${_kadr_flags}")
  endif()
endforeach()

include("${_kadr_ndk}/build/cmake/android.toolchain.cmake")
