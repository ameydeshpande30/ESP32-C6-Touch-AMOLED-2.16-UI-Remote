#pragma once
#include "lvgl.h"

namespace navigation {
// Slots 0 and 1 alternate as the committed BLE document and its replacement.
constexpr unsigned ready = 2, clock = 3;

inline unsigned destination(unsigned current, unsigned remote, lv_dir_t direction) {
    if (direction == LV_DIR_LEFT) {
        if (current == ready) return clock;
        if (current == clock) return remote;
        return ready;
    }
    if (direction == LV_DIR_RIGHT) {
        if (current == ready) return remote == ready ? clock : remote;
        if (current == clock) return ready;
        return clock;
    }
    return current;
}
}
