#pragma once
#include <cstdint>
#include <optional>

struct PairingKey {
    bool armed = false;
    std::optional<uint64_t> pressed;
    uint64_t previous = 0;

    bool sample(bool down, uint64_t now) {
        // A held key at boot or an unobserved interval during diagnostics is not a gesture.
        if (!down || now - previous > 300) {
            armed = !down;
            pressed.reset();
        }
        previous = now;
        if (!armed || !down) return false;
        if (!pressed) pressed = now;
        if (now - *pressed < 3000) return false;
        armed = false;
        return true;
    }
};
