#include "display.hpp"
#include "example_display.h"
#include "esp_lv_adapter.h"
#include "esp_log.h"
#include "lvgl.h"
#include "navigation.hpp"
#include <algorithm>
#include <atomic>
#include <cstdio>
#include <cstring>
#include <unistd.h>
#ifndef REMOTE_UI_NATIVE_TEST
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#endif

namespace {
struct Screen {
    remote_ui::Document document{};
    lv_obj_t *object{};
    lv_timer_t *timer{};
    uint32_t motion_start{};
    bool motion_frozen{};
    uint32_t motion_sample{};
    bool failed{};
};
Screen screens[4], pairing;
unsigned current = navigation::ready, remote_slot = navigation::ready;
bool pairing_visible;

bool fill(lv_layer_t *layer, const lv_area_t &area, lv_color_t color,
          uint16_t radius = 0, unsigned fade = 0, std::optional<uint32_t> bottom = {}) {
    lv_draw_task_t *task = lv_draw_add_task(layer, &area, LV_DRAW_TASK_TYPE_FILL);
    if (!task) return false;
    auto *dsc = static_cast<lv_draw_fill_dsc_t *>(lv_draw_task_get_draw_dsc(task));
    lv_draw_fill_dsc_init(dsc);
    dsc->color = color;
    if (bottom) {
        const lv_color_t stops[]{dsc->color, lv_color_hex(*bottom)};
        lv_grad_init_stops(&dsc->grad, stops, nullptr, nullptr, 2);
        lv_grad_vertical_init(&dsc->grad);
    }
    dsc->opa = LV_OPA_COVER * (100 - fade) / 100;
    dsc->radius = radius;
    lv_draw_finalize_task_creation(layer, task);
    return true;
}
const lv_font_t *font(uint16_t size) {
    switch (size) {
        case 12: return &lv_font_montserrat_12;
        case 20: return &lv_font_montserrat_20;
        case 24: return &lv_font_montserrat_24;
        case 32: return &lv_font_montserrat_32;
        case 40: return &lv_font_montserrat_40;
        case 48: return &lv_font_montserrat_48;
        default: return &lv_font_montserrat_16;
    }
}
void draw(lv_event_t *event) {
    auto &s = *static_cast<Screen *>(lv_event_get_user_data(event));
    lv_layer_t *layer = lv_event_get_layer(event);
    const lv_area_t full{0, 0, 479, 479};
    // Anchor the gradient to the entire screen, even on a pulse-only redraw.
    if (!fill(layer, full, lv_color_hex(s.document.background), 0, 0, s.document.background_end)) s.failed = true;
    for (size_t i = 0; i < s.document.count; ++i) {
        const auto &w = s.document.widgets[i];
        lv_area_t area{w.x, w.y, w.x + w.width - 1, w.y + w.height - 1};
        if (w.kind == remote_ui::Kind::text) {
            const lv_area_t old_clip = layer->_clip_area;
            const lv_area_t clip{std::max(old_clip.x1, area.x1), std::max(old_clip.y1, area.y1),
                                 std::min(old_clip.x2, area.x2), std::min(old_clip.y2, area.y2)};
            if (clip.x1 > clip.x2 || clip.y1 > clip.y2) continue;
            layer->_clip_area = clip;
            lv_draw_task_t *task = lv_draw_add_task(layer, &area, LV_DRAW_TASK_TYPE_LABEL);
            if (!task) s.failed = true;
            else {
                auto *dsc = static_cast<lv_draw_label_dsc_t *>(lv_draw_task_get_draw_dsc(task));
                lv_draw_label_dsc_init(dsc);
                dsc->text = w.text;
                dsc->font = font(w.font_size);
                dsc->align = w.align == remote_ui::Align::center ? LV_TEXT_ALIGN_CENTER :
                             w.align == remote_ui::Align::right ? LV_TEXT_ALIGN_RIGHT : LV_TEXT_ALIGN_LEFT;
                dsc->color = lv_color_hex(w.color);
                dsc->flag = LV_TEXT_FLAG_EXPAND;
                dsc->text_local = false;
                lv_draw_finalize_task_creation(layer, task);
            }
            layer->_clip_area = old_clip;
        } else {
            auto color = lv_color_hex(w.kind == remote_ui::Kind::rect ? w.color : w.track);
            const unsigned fade = s.timer ? remote_ui::motion_fade(w, s.motion_frozen ?
                s.motion_sample : lv_tick_elaps(s.motion_start)) : 0;
            if (w.color_end) color = lv_color_mix(lv_color_hex(*w.color_end), color, fade * 255 / 30);
            if (!fill(layer, area, color, w.radius, w.color_end ? 0 : fade)) s.failed = true;
            if (w.kind == remote_ui::Kind::progress) {
                const int width = w.width * w.value / 100;
                if (width) {
                    area.x2 = area.x1 + width - 1;
                    if (!fill(layer, area, lv_color_hex(w.color))) s.failed = true;
                }
            }
        }
    }
}
void stop_motion(Screen &s) {
    if (s.timer) { lv_timer_delete(s.timer); s.timer = nullptr; }
}
void animate(lv_timer_t *timer) {
    auto &s = *static_cast<Screen *>(lv_timer_get_user_data(timer));
    const uint32_t elapsed = lv_tick_elaps(s.motion_start);
    bool running = false;
    for (size_t i = 0; i < s.document.count; ++i) {
        const auto &w = s.document.widgets[i];
        if (!w.duration_ms) continue;
        const lv_area_t area{w.x, w.y, w.x + w.width - 1, w.y + w.height - 1};
        lv_obj_invalidate_area(s.object, &area);
        running |= !w.repeat || elapsed < uint32_t(w.duration_ms) * w.repeat;
    }
    if (!running) stop_motion(s);
}
constexpr uint32_t day = 86400;
std::atomic<uint32_t> clock_offset{day};
uint32_t monotonic_seconds() {
#ifdef REMOTE_UI_NATIVE_TEST
    return lv_tick_get() / 1000;
#else
    return esp_timer_get_time() / 1000000;
#endif
}
void update_clock() {
    const auto offset = clock_offset.load();
    if (offset == day) return;
    auto &s = screens[navigation::clock];
    auto &time = s.document.widgets[1];
    const unsigned seconds = (monotonic_seconds() % day + offset) % day;
    char value[6];
    std::snprintf(value, sizeof(value), "%02u:%02u", seconds / 3600, seconds / 60 % 60);
    if (!std::strcmp(time.text, value)) return;
    std::strcpy(time.text, value);
    if (s.document.count == 3) {
        s.document.count = 2;
        lv_obj_invalidate(s.object);
    }
    const lv_area_t area{time.x, time.y, time.x + time.width - 1, time.y + time.height - 1};
    lv_obj_invalidate_area(s.object, &area);
}
void pause_current() {
    auto &s = screens[current];
    s.motion_sample = lv_tick_elaps(s.motion_start);
    if (s.timer) lv_timer_pause(s.timer);
}
void show_current() {
    auto &s = screens[current];
    s.motion_start = lv_tick_get() - s.motion_sample;
    lv_screen_load(s.object);
    if (current == navigation::clock) update_clock();
    if (s.timer) lv_timer_resume(s.timer);
}
void swipe_app(lv_event_t *event) {
    if (pairing_visible || lv_event_get_current_target(event) != screens[current].object) return;
    auto *input = lv_indev_active();
    if (!input) return;
    const unsigned next = navigation::destination(current, remote_slot, lv_indev_get_gesture_dir(input));
    if (next == current) return;
    lv_indev_wait_release(input);
    pause_current();
    current = next;
    show_current();
}
bool prepare(Screen &s) {
    s.failed = false;
    s.motion_frozen = false;
    for (size_t i = 0; i < s.document.count; ++i) {
        const auto &w = s.document.widgets[i];
        if (w.kind != remote_ui::Kind::text) continue;
        const auto *face = font(w.font_size);
        lv_point_t measured;
        lv_text_get_size(&measured, w.text, face, 0, 0, LV_COORD_MAX, LV_TEXT_FLAG_EXPAND);
        ESP_LOGI("remote-ui", "Text widget %u: font=%u line=%u baseline=%d measured=%ldx%ld box=%u,%u %ux%u",
                 static_cast<unsigned>(i), w.font_size, face->line_height, face->base_line,
                 static_cast<long>(measured.x), static_cast<long>(measured.y), w.x, w.y, w.width, w.height);
        if (face->line_height != remote_ui::font_line_height(w.font_size) ||
            (w.font_size != 16 && measured.y > w.height)) return false;
    }
    s.object = lv_obj_create(nullptr);
    if (!s.object) return false;
    lv_obj_remove_style_all(s.object);
    lv_obj_set_scrollable(s.object, false);
    lv_obj_set_clickable(s.object, &s != &pairing);
    lv_obj_set_gesture_bubble(s.object, false);
    if (!lv_obj_add_event_cb(s.object, draw, LV_EVENT_DRAW_MAIN, &s) ||
        (&s != &pairing && !lv_obj_add_event_cb(s.object, swipe_app, LV_EVENT_GESTURE, nullptr))) {
        lv_obj_delete(s.object); s.object = nullptr;
        return false;
    }
    s.motion_start = lv_tick_get();
    for (size_t i = 0; i < s.document.count; ++i) {
        if (!s.document.widgets[i].duration_ms) continue;
        s.timer = lv_timer_create(animate, 50, &s);
        if (!s.timer) { lv_obj_delete(s.object); s.object = nullptr; return false; }
        lv_timer_pause(s.timer);
        break;
    }
    return true;
}
void text(remote_ui::Document &d, const char *message, uint16_t y,
          uint16_t size, uint32_t color) {
    auto &w = d.widgets[d.count++];
    w.kind = remote_ui::Kind::text;
    w.x = 24; w.y = y; w.width = 432; w.height = font(size)->line_height;
    w.color = color; w.font_size = size; w.align = remote_ui::Align::center;
    std::snprintf(w.text, sizeof(w.text), "%s", message);
}
void waiting(remote_ui::Document &d) {
    d = {};
    d.background = 0x151a17;
    auto &marker = d.widgets[d.count++];
    marker.kind = remote_ui::Kind::rect;
    marker.x = 224; marker.y = 100; marker.width = marker.height = 32;
    marker.radius = 16; marker.color = 0xd6ed87;
    marker.duration_ms = 2000;
    text(d, "Ready when", 208, 40, 0xf2f5ed);
    text(d, "you are.", 268, 40, 0xf2f5ed);
    text(d, "Connect over Bluetooth", 354, 16, 0xb9c2b3);
    text(d, "C6-Remote-UI", 380, 16, 0xb9c2b3);
}
struct Capture {
    uint32_t id{}, start{};
    unsigned rows{};
    bool failed{};
    char record[1984]{};
};
struct MotionProbe {
    struct Sample { uint32_t tick; uint16_t color; };
    Sample samples[128]{};
    unsigned count{};
};
void probe_tile(lv_event_t *event) {
    auto &probe = *static_cast<MotionProbe *>(lv_event_get_user_data(event));
    const auto *area = static_cast<const lv_area_t *>(lv_event_get_param(event));
    auto *display = static_cast<lv_display_t *>(lv_event_get_current_target(event));
    const auto *buffer = lv_display_get_buf_active(display);
    constexpr int x = 232, y = 125;
    if (!area || !buffer || !buffer->data || probe.count == 128 ||
        x < area->x1 || x > area->x2 || y < area->y1 || y > area->y2) return;
    const unsigned offset = (y - area->y1) * buffer->header.stride + (x - area->x1) * 2;
    if (offset + 2 > buffer->data_size) return;
    uint16_t color;
    std::memcpy(&color, buffer->data + offset, sizeof(color));
    probe.samples[probe.count++] = {lv_tick_get(), color};
}
void capture_tile(lv_event_t *event) {
    auto &capture = *static_cast<Capture *>(lv_event_get_user_data(event));
    if (capture.failed) return;
    auto *display = static_cast<lv_display_t *>(lv_event_get_current_target(event));
    const auto *area = static_cast<const lv_area_t *>(lv_event_get_param(event));
    const auto *buffer = lv_display_get_buf_active(display);
    if (!area || !buffer || !buffer->data || area->x1 != 0 || area->x2 != 479 ||
        area->y1 != static_cast<int32_t>(capture.rows) || area->y2 < area->y1 || area->y2 >= 480 ||
        lv_display_get_color_format(display) != LV_COLOR_FORMAT_RGB565 ||
        buffer->header.stride < 960 ||
        uint32_t(area->y2 - area->y1) * buffer->header.stride + 960 > buffer->data_size ||
        lv_tick_elaps(capture.start) > 15000) {
        capture.failed = true; return;
    }
    constexpr char hex[] = "0123456789abcdef";
    for (int y = area->y1; y <= area->y2; ++y) {
        if (lv_tick_elaps(capture.start) > 15000) { capture.failed = true; return; }
        const auto *row = buffer->data + (y - area->y1) * buffer->header.stride;
        const int prefix = std::snprintf(capture.record, sizeof(capture.record),
            "C6CAP ROW %lu %u 0 %d 480 ", static_cast<unsigned long>(capture.id), capture.rows, y);
        for (unsigned i = 0; i < 960; ++i) {
            capture.record[prefix + i * 2] = hex[row[i] >> 4];
            capture.record[prefix + i * 2 + 1] = hex[row[i] & 15];
        }
        capture.record[prefix + 1920] = '\n';
        const size_t length = prefix + 1921;
        if (write(STDOUT_FILENO, capture.record, length) != static_cast<ssize_t>(length)) {
            capture.failed = true; return;
        }
        ++capture.rows;
    }
}
}
bool display_sync_clock(uint32_t seconds_since_midnight) {
    if (seconds_since_midnight >= day) return false;
    clock_offset.store((seconds_since_midnight + day - monotonic_seconds() % day) % day);
    return true;
}
bool display_start() {
    if (example_display_start() != ESP_OK || esp_lv_adapter_lock(-1) != ESP_OK) return false;
    waiting(screens[current].document);
    auto &clock = screens[navigation::clock];
    clock.document.background = 0x151a17;
    text(clock.document, "LOCAL TIME", 146, 20, 0xd6ed87);
    text(clock.document, "--:--", 214, 48, 0xf2f5ed);
    text(clock.document, "Send a screen to sync", 312, 16, 0xb9c2b3);
    if (!prepare(screens[current]) || !prepare(clock)) {
        esp_lv_adapter_unlock(); return false;
    }
    clock.timer = lv_timer_create([](lv_timer_t *) { update_clock(); }, 1000, nullptr);
    const bool ready = clock.timer != nullptr;
    if (ready) {
        lv_timer_pause(clock.timer);
        lv_obj_t *boot = lv_screen_active();
        show_current();
        lv_refr_now(nullptr);
        if (boot) lv_obj_delete(boot);
    }
    const bool success = ready && !screens[current].failed;
    esp_lv_adapter_unlock();
    return success;
}
bool display_apply(const remote_ui::Document &document) {
    if (esp_lv_adapter_lock(-1) != ESP_OK) return false;
    const unsigned next = remote_slot == navigation::ready ? 0 : remote_slot ^ 1;
    Screen &candidate = screens[next];
    candidate.document = document;
    // Keep headroom for transient draw tasks and font rasterization, not a framebuffer.
    lv_mem_monitor_t memory{};
    lv_mem_monitor(&memory);
    bool success = !pairing_visible && memory.free_biggest_size >= 32768 && prepare(candidate);
    if (success) {
        lv_screen_load(candidate.object);
        lv_refr_now(nullptr);
        success = !candidate.failed;
        if (success) {
            pause_current();
            if (remote_slot != navigation::ready) {
                auto &old = screens[remote_slot];
                stop_motion(old);
                lv_obj_delete(old.object);
                old.object = nullptr;
            }
            current = remote_slot = next;
            if (candidate.timer) {
                candidate.motion_start = lv_tick_get();
                lv_timer_resume(candidate.timer);
            }
        } else {
            lv_screen_load(screens[current].object);
            lv_refr_now(nullptr);
        }
    }
    if (!success && candidate.object) {
        stop_motion(candidate);
        lv_obj_delete(candidate.object); candidate.object = nullptr;
    }
    esp_lv_adapter_unlock();
    return success;
}
bool display_passkey(uint32_t passkey) {
    if (esp_lv_adapter_lock(-1) != ESP_OK) return false;
    if (pairing.object) { esp_lv_adapter_unlock(); return false; }
    char message[7];
    std::snprintf(message, sizeof(message), "%06lu", static_cast<unsigned long>(passkey));
    pairing.document = {};
    pairing.document.background = 0x151a17;
    text(pairing.document, "Pair on your laptop", 152, 24, 0xf2f5ed);
    text(pairing.document, message, 220, 48, 0xd6ed87);
    text(pairing.document, "Enter this Bluetooth code", 314, 16, 0xb9c2b3);
    const bool ready = prepare(pairing);
    if (ready) {
        pause_current();
        lv_screen_load(pairing.object);
        lv_refr_now(nullptr);
        pairing_visible = true;
    }
    esp_lv_adapter_unlock();
    return ready && !pairing.failed;
}
void display_hide_passkey() {
    if (esp_lv_adapter_lock(-1) != ESP_OK) return;
    if (pairing.object) {
        show_current();
        lv_refr_now(nullptr);
        lv_obj_delete(pairing.object); pairing.object = nullptr;
        pairing.document = {};
    }
    pairing_visible = false;
    esp_lv_adapter_unlock();
}
bool display_capture() {
    if (esp_lv_adapter_lock(-1) != ESP_OK) return false;
    auto *display = lv_display_get_default();
    if (pairing_visible || !display || lv_display_get_rotation(display) != LV_DISPLAY_ROTATION_0) {
        esp_lv_adapter_unlock(); return false;
    }
    Screen &screen = screens[current];
    screen.motion_sample = lv_tick_elaps(screen.motion_start);
    screen.motion_frozen = true;
    if (screen.timer) lv_timer_pause(screen.timer);
    Capture capture{};
    capture.id = capture.start = lv_tick_get();
    auto *event = lv_display_add_event_cb(display, capture_tile, LV_EVENT_FLUSH_START, &capture);
    if (!event) {
        screen.motion_frozen = false;
        if (screen.timer) lv_timer_resume(screen.timer);
        esp_lv_adapter_unlock(); return false;
    }
    for (size_t i = 0; i < screen.document.count; ++i) {
        const auto &w = screen.document.widgets[i];
        if (w.duration_ms) std::printf("C6MOTION %u %lu %u %lu\n", static_cast<unsigned>(i),
            static_cast<unsigned long>(screen.motion_sample),
            remote_ui::motion_fade(w, screen.motion_sample), static_cast<unsigned long>(capture.start));
    }
    std::printf("C6CAP BEGIN %lu 480 480 RGB565_LE\n", static_cast<unsigned long>(capture.id));
    std::fflush(stdout);
    lv_obj_invalidate(lv_screen_active());
    lv_refr_now(display);
    lv_display_remove_event_cb_with_user_data(display, capture_tile, &capture);
    const bool success = !capture.failed && capture.rows == 480;
    std::printf("C6CAP END %lu %u %s\n", static_cast<unsigned long>(capture.id),
                capture.rows, success ? "OK" : "FAILED");
    std::fflush(stdout);
    screen.motion_frozen = false;
    screen.motion_start += lv_tick_elaps(capture.start);
    if (screen.timer) lv_timer_resume(screen.timer);
    esp_lv_adapter_unlock();
    return success;
}
bool display_motion_probe() {
#ifdef REMOTE_UI_NATIVE_TEST
    return false;
#else
    if (esp_lv_adapter_lock(-1) != ESP_OK) return false;
    auto *display = lv_display_get_default();
    if (!display || pairing_visible) { esp_lv_adapter_unlock(); return false; }
    static MotionProbe probe;
    static bool registered = false;
    if (registered) { esp_lv_adapter_unlock(); return false; }
    probe = {};
    auto *event = lv_display_add_event_cb(display, probe_tile, LV_EVENT_FLUSH_START, &probe);
    registered = event != nullptr;
    esp_lv_adapter_unlock();
    if (!event) return false;
    // Observe normal timer-driven flushes only: do not invalidate or force a refresh.
    vTaskDelay(pdMS_TO_TICKS(6000));
    if (esp_lv_adapter_lock(-1) != ESP_OK) return false;
    lv_display_remove_event_cb_with_user_data(display, probe_tile, &probe);
    registered = false;
    esp_lv_adapter_unlock();
    std::printf("C6PROBE BEGIN %u 232 125\n", probe.count);
    for (unsigned i = 0; i < probe.count; ++i)
        std::printf("C6PROBE SAMPLE %lu %u\n", static_cast<unsigned long>(probe.samples[i].tick), probe.samples[i].color);
    std::printf("C6PROBE END %u\n", probe.count);
    std::fflush(stdout);
    return probe.count > 0;
#endif
}
