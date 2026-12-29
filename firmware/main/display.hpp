#pragma once
#include "remote_ui.hpp"

bool display_start();
bool display_sync_clock(uint32_t seconds_since_midnight);
bool display_end_session();
bool display_apply(const remote_ui::Document &document);
using SaveApp = remote_ui::Error (*)(unsigned slot, const char *json, size_t length);
// A null save callback permits only legacy updates and explicit startup restores.
remote_ui::Error display_update(const remote_ui::Document &document, const char *json, size_t length,
                                SaveApp save, unsigned restore = remote_ui::app_slots);
bool display_list(unsigned index, remote_ui::AppReply &reply);
bool display_passkey(uint32_t passkey);
void display_hide_passkey();
bool display_capture();
bool display_motion_probe();
