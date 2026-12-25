# BMC Widget Stories

Documentation of official widgets for the Braiins Deck. Each document captures user stories, behavior, and constraints
for a single widget.

## Widgets

### [Clock Widget](clock.md)

A clock widget with an analog (round or rectangular) or digital face, optional date, seconds, and timezone readouts, a
configurable numeral weight, and a next-alarm indicator. Renders at all four widget sizes on BMC100 and in its own
digital layout on BMM101, scales to fit the BMM100 and BFM100 panels, and recolours for night mode.

### [Weather Widget](weather.md)

A widget that shows current weather and forecast data for a chosen location, with hourly and daily forecast layouts
across the shared rectangular widget sizes and in BMM101's own frame. Reads weather data from the Braiins Forge Nexus
API, follows device localization and timezone settings, and lets users choose whether forecast times use the location or
device timezone.
