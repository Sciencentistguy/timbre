#pragma once

#include <stdbool.h>
#include <stddef.h>

#pragma clang assume_nonnull begin

// All strings are UTF-8. Free those that these functions return with TimbreStringFree. src/settings.rs defines the
// settings' JSON, and src/engine.rs the status's. An engine's functions can be called from any thread, and do not wait
// for Core Audio, other than TimbreEngineDestroy, which can wait for a second.

typedef struct TimbreEngine TimbreEngine;

/// The highest absolute sample values since the last reading, for the left and right channels.
typedef struct {
    float input[2];
    float output[2];
} TimbreLevels;

/// Starts turned off. Follows the default output device unless `device_uid` is given. `on_change` is called on another
/// thread whenever the status changes, until the engine is destroyed.
TimbreEngine *TimbreEngineCreate(const char *_Nullable device_uid, void (*on_change)(void *_Nullable context),
                                 void *_Nullable context);
void TimbreEngineDestroy(TimbreEngine *engine);

void TimbreEngineSetEnabled(TimbreEngine *engine, bool enabled);
/// Sets how one device is equalised. The engine leaves the audio alone after switching to another device until it is
/// configured for that one. Returns false if `json` is invalid.
bool TimbreEngineConfigure(TimbreEngine *engine, const char *device_uid, const char *json);
/// Looks again at anything that macOS does not report, such as permissions.
void TimbreEngineCheck(TimbreEngine *engine);

char *TimbreEngineCopyStatus(TimbreEngine *engine);
TimbreLevels TimbreEngineTakeLevels(TimbreEngine *engine);
/// Writes the recent output level around each of the ascending `frequencies`, in decibels relative to full scale.
void TimbreEngineReadSpectrum(TimbreEngine *engine, double sample_rate, const float *frequencies, float *levels,
                              size_t count);

/// Also writes how many decibels were taken off to prevent clipping. Returns false if `json` is invalid.
bool TimbreCalculateResponse(const char *json, size_t channel, double sample_rate, const double *frequencies,
                             double *decibels, size_t count, double *headroom);

/// Reads an Easy Effects or Equalizer APO preset. Returns {"settings", "warnings"} or {"error"}.
char *TimbreImportPreset(const char *text);
/// Writes an Easy Effects preset. Returns null if `json` is invalid.
char *_Nullable TimbreExportPreset(const char *json);

void TimbreStringFree(char *_Nullable string);

#pragma clang assume_nonnull end
