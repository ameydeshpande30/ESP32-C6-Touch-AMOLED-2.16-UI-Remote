#include "remote_ui.hpp"
#include <cstring>

namespace remote_ui {
static void put16(uint8_t *p, uint16_t x) { p[0] = x; p[1] = x >> 8; }
static void put32(uint8_t *p, uint32_t x) {
    for (unsigned i = 0; i < 4; ++i) p[i] = x >> (8 * i);
}
std::array<uint8_t, 12> Status::bytes() const {
    std::array<uint8_t, 12> b{};
    b[0] = 1; b[1] = static_cast<uint8_t>(state);
    put32(b.data() + 2, id);
    put16(b.data() + 6, static_cast<uint16_t>(error));
    put16(b.data() + 8, received);
    return b;
}
Status Transfer::reject(uint32_t id, Error error, bool discard) {
    status_ = {State::rejected, id, error, received_};
    if (discard) { active_id_ = 0; expected_ = received_ = 0; }
    return status_;
}
bool Transfer::expire(uint64_t now) {
    if (!active_id_ || now - last_ms_ < 10000) return false;
    reject(active_id_, Error::timeout, true);
    return true;
}
void Transfer::disconnect() {
    reply_.reset();
    if (active_id_) reject(active_id_, Error::cancelled, true);
}
Status Transfer::frame(const uint8_t *p, size_t n, uint64_t now, Apply apply, void *ctx,
                       bool (*sync_clock)(uint32_t), bool (*list)(unsigned, AppReply &),
                       bool (*end_session)()) {
    reply_.reset();
    const uint32_t id = n >= 6 ? uint32_t(p[2]) | uint32_t(p[3]) << 8 |
        uint32_t(p[4]) << 16 | uint32_t(p[5]) << 24 : 0;
    if (n < 8 || n > 20 || p[0] != 1 || !id)
        return reject(id, Error::malformed, id == active_id_);
    const uint16_t arg = uint16_t(p[6]) | uint16_t(p[7]) << 8;
    const uint8_t op = p[1];
    if (op == 7) {
        if (active_id_) return reject(id, Error::busy, false);
        if (n != 8 || arg || !end_session) return reject(id, Error::malformed, false);
        if (!end_session()) return reject(id, Error::render, false);
        status_ = {State::applied, id, Error::ok, 0};
        return status_;
    }
    if (op == 6) {
        if (active_id_) return reject(id, Error::busy, false);
        if (n != 8 || arg >= app_slots || !list) return reject(id, Error::malformed, false);
        AppReply bytes{1, 6};
        put32(bytes.data() + 2, id);
        bytes[6] = arg;
        if (!list(arg, bytes)) return reject(id, Error::render, false);
        reply_ = bytes;
        status_ = {State::applied, id, Error::ok, 0};
        return status_;
    }
    if (op == 5) {
        if (active_id_) return reject(id, Error::busy, false);
        if (n != 9 || arg >= 1440 || p[8] >= 60 || !sync_clock)
            return reject(id, Error::malformed, false);
        if (!sync_clock(arg * 60u + p[8])) return reject(id, Error::render, false);
        status_ = {State::applied, id, Error::ok, 0};
        return status_;
    }
    if (op < 1 || op > 4) return reject(id, Error::malformed, id == active_id_);
    if (op == 1) {
        if (n != 8) return reject(id, Error::malformed, false);
        if (!arg || arg > max_document) return reject(id, Error::limit, false);
        if (active_id_) return reject(id, Error::busy, false);
        active_id_ = id; expected_ = arg; received_ = 0; last_ms_ = now;
    } else {
        if (!active_id_ || id != active_id_) return reject(id, Error::order, false);
        if (op == 2) {
            if (n == 8) return reject(id, Error::malformed, true);
            if (arg != received_) return reject(id, Error::order, true);
            if (received_ + n - 8 > expected_) return reject(id, Error::limit, true);
            std::memcpy(buffer_.data() + received_, p + 8, n - 8);
            received_ += n - 8;
            last_ms_ = now;
        } else if (op == 3 || op == 4) {
            if (n != 8 || arg) return reject(id, Error::malformed, true);
            if (op == 4) return reject(id, Error::cancelled, true);
            if (received_ != expected_) return reject(id, Error::order, true);
            buffer_[received_] = '\0';
            const Error result = apply(buffer_.data(), received_, ctx);
            if (result != Error::ok) return reject(id, result, true);
            status_ = {State::applied, id, Error::ok, received_};
            active_id_ = 0; expected_ = received_ = 0;
            return status_;
        } else return reject(id, Error::malformed, true);
    }
    status_ = {State::receiving, id, Error::ok, received_};
    return status_;
}
}
