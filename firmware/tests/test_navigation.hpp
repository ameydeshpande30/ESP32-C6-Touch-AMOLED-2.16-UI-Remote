#pragma once
#include <cassert>

namespace {
lv_indev_data_t finger{};
void touch(lv_indev_t *input, int x, int y, lv_indev_state_t state = LV_INDEV_STATE_PRESSED) {
    finger.point = {x, y};
    finger.state = state;
    lv_indev_read(input);
}
void test_navigation() {
    auto *input = lv_indev_create();
    lv_indev_set_type(input, LV_INDEV_TYPE_POINTER);
    lv_indev_set_read_cb(input, [](lv_indev_t *, lv_indev_data_t *data) { *data = finger; });
    auto swipe = [input](int from, int to) {
        touch(input, from, 240);
        touch(input, (from + to) / 2, 240);
        touch(input, to, 240);
        touch(input, to, 240, LV_INDEV_STATE_RELEASED);
    };
    auto *ready_screen = lv_screen_active();
    swipe(240, 244);
    touch(input, 240, 40);
    touch(input, 242, 360);
    touch(input, 242, 360, LV_INDEV_STATE_RELEASED);
    assert(lv_screen_active() == ready_screen);
    swipe(400, 80);
    auto *clock_screen = lv_screen_active();
    assert(clock_screen != ready_screen);
    auto &clock = screens[current].document.widgets[1];
    assert(!std::strcmp(clock.text, "--:--"));
    assert(!display_sync_clock(86400));
    assert(display_sync_clock(86398));
    lv_tick_inc(1000);
    lv_timer_handler();
    assert(!std::strcmp(clock.text, "23:59"));
    lv_tick_inc(1000);
    lv_timer_handler();
    assert(!std::strcmp(clock.text, "00:00"));
    swipe(80, 400);
    assert(lv_screen_active() == ready_screen);

    remote_ui::Document document;
    waiting(document);
    document.background = 0x123456;
    assert(display_apply(document));
    auto *remote_screen = lv_screen_active();
    auto *motion = screens[current].timer;
    swipe(400, 80);
    assert(lv_screen_active() == ready_screen && lv_timer_get_paused(motion));
    swipe(400, 80);
    assert(lv_screen_active() == clock_screen);
    assert(display_passkey(123456));
    auto *passkey = lv_screen_active();
    swipe(80, 400);
    swipe(400, 80);
    assert(!display_capture() && !display_apply(document));
    assert(lv_screen_active() == passkey);
    display_hide_passkey();
    assert(lv_screen_active() == clock_screen);
    swipe(400, 80);
    assert(lv_screen_active() == remote_screen && screens[current].timer == motion);
    assert(!lv_timer_get_paused(motion) && screens[current].document.background == 0x123456);
    swipe(80, 400);
    assert(lv_screen_active() == clock_screen);
    document.background = 0xabcdef;
    assert(display_apply(document));
    assert(lv_screen_active() == screens[current].object && screens[current].document.background == 0xabcdef);
    lv_indev_delete(input);
}
}
