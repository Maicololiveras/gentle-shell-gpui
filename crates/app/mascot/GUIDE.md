# Gentle's mascot

Gentle, the agent that handles the other ones, has a face made of pixels. The
app's is a rose that opens, in the theme's color. To give it another, write `mascot.json` in this
folder; a couple of seconds after each save the app shows it. Delete the file
to have the rose back.

- `colors`: a letter for each color, as `#rrggbb`.
- `frames`: 1 to 24 pictures of the same size, each a list of rows of text with
  a letter per pixel. A `.` is see-through. Up to 32 × 32; 16 × 16 is best, as
  it shows from 18 to 36 px tall.

The first frame is closed or asleep and the last one is at rest: that is the one
seen most, so give it the face. The frames play in order when it shows, and back
and forth while Gentle works. Five or six are enough.

To make it read well: one clear outline, two or three shades for each color,
eyes of two pixels apart from the edges, and no thin details. It sits on dark
and on light themes, so don't count on the background.

If the file has a mistake the rose stays and `error.txt` here says what to fix.
The whole file is at most 64 KiB.

A small one, a cat that opens its eyes:

```json
{
  "colors": { "c": "#e8a05c", "d": "#a8642f", "e": "#2a1a12" },
  "frames": [
    ["d......d", "dd....dd", "dccccccd", "dccccccd", "dddccddd", "dccccccd", ".dddddd."],
    ["d......d", "dd....dd", "dccccccd", "dceccecd", "dceccecd", "dccccccd", ".dddddd."]
  ]
}
```
