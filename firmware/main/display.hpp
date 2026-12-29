#pragma once
#include "remote_ui.hpp"

bool display_start();
bool display_sync_clock(uint32_t seconds_since_midnight);
bool display_apply(const remote_ui::Document &document);
bool display_passkey(uint32_t passkey);
void display_hide_passkey();
bool display_capture();
bool display_motion_probe();
