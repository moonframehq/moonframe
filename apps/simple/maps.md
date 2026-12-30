# Map Explorer

Mount `map-explorer` in a growing Simple window. A stable parent and component
`id` keep the user's saved places, personal guides, itinerary and display
preferences across restarts.

```luau
local explore = use "map-explorer"

return mod {
    view = function()
        return explore {
            id = "waterfront",
            title = "San Francisco",
            places = {
                { id = "pier", name = "Pier 39", category = "Waterfront",
                  lat = 37.8087, lon = -122.4098 },
                { id = "tower", name = "Coit Tower", category = "Landmark",
                  lat = 37.8024, lon = -122.4058 },
                { id = "ferry", name = "Ferry Building", category = "Market",
                  lat = 37.7955, lon = -122.3937, address = "1 Ferry Building" },
            },
            guides = { { name = "On the bay", places = { "pier", "ferry" } } },
            route = { "pier", "tower", "ferry" },
            travel = "walk",
            style = "carto-voyager",
        }
    end,
}
```

## Use the window

- Search **Places** or **Saved** by name, category, address, note or description.
  Search uses literal substrings and ASCII case folding across the entire list.
  The list and overview show the same page of 12 places. Select a numbered
  pin or row for details. The list also works when pins overlap.
- Choose **Save** to bookmark a place. **Organize** adds or removes it from
  personal guides. **Guides** also shows read-only collections from the window.
- **Add stop** appends a place. In **Route**, move stops up or down, remove
  them, undo the last edit, or save the ordered trip as a personal guide.
  **Use as route** copies a guide into the itinerary. The original stays intact.
- **View panorama** opens a supplied local image for zooming and panning.
  Missing or remote sources leave the option unavailable. The viewer displays
  a flat image and does not reproject a 360° scene.

## Data contract

Each place needs a name and numeric latitude and longitude in degrees.
Use unique stable string IDs, which default to names. The first valid place
for each ID wins. Optional details include `category`, `address`, `note`,
`about`, `warning`, `facts = { { label, value } }` and
`panorama = { src, credit? }`. Use an image path the host can read, such as
a file in the app or `~/.cache/moonframe/images/`. The host checks file access.

Pass fresh props to replace the collection. Bookmarks, guide entries and route
stops reference IDs, so keep IDs consistent. A missing stop blocks routing
until removed or restored. The initial `route` follows the window until the
first local edit. Routes hold up to 25 distinct IDs. The travel modes are
`walk` (default), `bike` and `car`. The styles are `carto-voyager` (default),
`carto-light` and `carto-dark`.

Supply optional `directions` as a list of records. Each needs `stops` (the
ordered place IDs) and `mode`. Include any available `steps` (instruction
strings), `meters`, `seconds` and `points` (the actual route geometry as flat
latitude, longitude pairs). Results apply only to the exact order and mode.
Keep the geometry in sync with the place coordinates. The explorer rejects
two-point lines, copies of the stops alone and invalid coordinates. It cannot
verify the provenance of caller-supplied data. Keep snapshots within
Moonframe's component prop budget.

## Privacy and offline operation

The initial view is a north-up coordinate plot. Search, details and trip
editing work locally. The component never asks for device location or looks
up a place online. It uses `place-card` without the lookup name or links.
It does not mount `trip-map`, which automatically requests routes.

**Load streets** allows the host's `ui.map` to request visible tiles from
CARTO. **Go offline** returns to the plot. For trips without supplied
directions, **Get directions** separately sends the ordered coordinates and
mode to `routing.openstreetmap.de` through the host. The host may draw faint
straight connectors while the route is unavailable. Only a matching host
response supplies a travel time and distance. No response means no estimate.
Use **End directions** to remove the request. Editing the route, changing
mode or leaving Route also clears it. Already sent requests cannot be recalled.

The host needs map support for online tiles and routing. If either service
is unavailable, the local view and supplied data remain usable. Search text,
selection, online consent and live route results stay out of component state.
Reopening or replacing the snapshot returns to offline mode. No prop enables
network access, and the enclosing window cannot send control messages to the
guarded component.
