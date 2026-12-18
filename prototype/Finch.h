#pragma once
#include "SinglePortModule.h"
#include "graphics/Screen.h"
#include "graphics/ScreenFonts.h"

struct FinchTransfer {
    uint32_t sender, id;
    uint8_t seen;
};
static_assert(sizeof(FinchTransfer) == 12);
extern "C" bool finch_receive(FinchTransfer *, uint32_t, const uint8_t *, size_t, uint8_t *);

class Finch final : public SinglePortModule {
    FinchTransfer state{};
    uint8_t pixels[576]{};

  public:
    Finch() : SinglePortModule("FerriFinch", meshtastic_PortNum_PRIVATE_APP) {}

    ProcessMessage handleReceived(const meshtastic_MeshPacket &packet) override {
        const auto &payload = packet.decoded.payload;
        if (finch_receive(&state, packet.from, payload.bytes, payload.size, pixels))
            LOG_INFO("FerriFinch image %08x passes %x", state.id, state.seen);
        return ProcessMessage::CONTINUE;
    }

    bool wantUIFrame() override { return true; }
    void drawFrame(OLEDDisplay *display, OLEDDisplayUiState *, int16_t x, int16_t y) override {
        display->setTextAlignment(TEXT_ALIGN_LEFT);
        display->setFont(FONT_SMALL);
        display->drawString(x, y, state.seen ? (state.seen == 15 ? "FerriFinch" : "FerriFinch preview") : "Waiting for image");
        if (state.seen)
            display->drawXbm(x + (display->getWidth() - 96) / 2, y + 14, 96, 48, pixels);
    }
};
