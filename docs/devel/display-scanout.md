# Display Scanout

How `bmc-openwrt` turns a composited frame into the buffer the Deck's panel scans out.

## Pipeline

The compositor renders every frame into a double-buffered `XRGB8888` buffer in natural RGB order and page-flips it
whole. The 270 degree scanout transform and the visible-area crop come from the `DisplayProfile` (see
[Supported Platforms](platforms.md)).

Screen captures read the rendered frame back, so they show widget design colors exactly as drawn. The gallery shows the
same, since it renders through `bmc-render` without the compositor.

## Why every flip carries the whole frame

The LTDC scans the whole frame out to the Deck's ST7703 panel in DSI video mode every refresh, and its plane has no
`FB_DAMAGE_CLIPS`, so sending only the regions that changed would save nothing.
