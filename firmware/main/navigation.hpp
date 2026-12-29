#pragma once
#include "lvgl.h"
#include "remote_ui.hpp"
#include <algorithm>
#include <array>

namespace navigation {
constexpr unsigned ready = 0, clock = 1, legacy = 2, named = 3;
constexpr unsigned count = named + remote_ui::app_slots;
constexpr unsigned vacant = count + 1;

struct Order {
    // Logical slot -> stable LVGL backing screen. One extra screen stages replacements.
    std::array<unsigned, count> slots;
    std::array<unsigned, count> history{};
    unsigned home = ready;
    Order() {
        slots.fill(vacant);
        slots[ready] = ready;
        slots[clock] = clock;
    }
    unsigned active() const { return history.front(); }
    void focus(unsigned slot) {
        auto end = std::remove(history.begin(), history.end(), slot);
        if (end == history.end()) --end;
        std::move_backward(history.begin(), end, end + 1);
        history.front() = slot;
    }
    void forget(unsigned slot) {
        std::fill(std::remove(history.begin(), history.end(), slot), history.end(), home);
        slots[slot] = vacant;
    }
    unsigned destination(lv_dir_t direction) const {
        if (direction != LV_DIR_LEFT && direction != LV_DIR_RIGHT) return active();
        unsigned next = active();
        do {
            next = (next + (direction == LV_DIR_LEFT ? 1 : count - 1)) % count;
        } while (slots[next] == vacant);
        return next;
    }
};
}
