# Create a Gentle Dot package

Ask an agent: “Use `flower.png` and a copy of `docs/examples/dot-style.json`. Set the accent to `#89cfff`, disable motion and create and validate `blue.themedot` in this directory. Don't install it.”

Run `gentle-shell-gpui --themedot --help` (or `--themedot -h`) to print usage and exit with status 0. Invalid arguments print usage to standard error instead.

Edit the [example style](examples/dot-style.json) locally, then run:

```sh
gentle-shell-gpui --themedot create flower.png blue.themedot --style dot-style.json
gentle-shell-gpui --themedot validate blue.themedot
```

Both commands run without starting a session or opening a window. Exit status 0 means success; 1 means invalid arguments, invalid data or a file error. Choose a new `.themedot` destination: creation never overwrites an existing file. Validation never installs a package.

`create` accepts a PNG, JPEG or v1 package. It rejects v2 and v3 inputs even with `--style`, so it cannot silently discard styling or working frames. Use `validate` to check any supported version.

## Preview and apply

Under **Configuration → General → Gentle Dot**, select **Classic rose**, **3D rose**, **Lotus** or **Sunflower** to preview a built-in avatar. Choose **Apply avatar** to keep it or **Cancel** to keep your current avatar. These are still images, not animated packages. Applying one resets any imported Dot style and working frames; the application theme stays unchanged.

In **Configuration → General → Gentle Dot**, choose **Import avatar** and select the package. The preview shows the image, bubble shape, accent rim, background and text colors, and chat spacing. Subtle motion uses the app's entrance animation unless reduced motion is on. **Cancel** leaves the active appearance unchanged. **Apply avatar** saves the previewed image, style and any working frames together, without rereading the source or changing the application theme. If saving fails, the previous appearance stays active.

A plain PNG, JPEG or v1 package supplies only the avatar: applying it removes any Dot style override and follows the current Appearance settings. **Restore rose** resets both the image and style. The app stores the normalized package as `gentle-dot.themedot` in its own data directory. It still reads the older `gentle-dot-v1.png` when no package exists. Reset removes or masks the legacy fallback without changing the original import.

## Wire format

The package is one UTF-8 JSON object (at most 3 MiB). Every field listed for its version is required. Unknown and duplicate fields, nulls and other versions are invalid.

- **v1**: `version` is the integer `1`; `avatar` is a standard base64 PNG or JPEG. Omit `--style` to create this format: `gentle-shell-gpui --themedot create flower.png flower.themedot`.
- **v2**: `version` is the integer `2`; `avatar` has the same encoding; `style` is the object below, not a filename or a JSON string. The CLI takes that object from a local regular file of at most 16 KiB. Paths on the command line are not embedded.
- **v3**: `version` is the integer `3`; keep the v2 `style` and a still `avatar`. Add `working`, an ordered array of exactly 16 base64 images encoded like `avatar`. The entire file must fit in 3 MiB both before and after conversion to normalized PNGs. Use 192 × 192 transparent PNGs. The preview and working bubble loop at 10 frames per second. With reduced motion or `motion: off`, they show frame 9 without animation. Idle, waiting, and stopped bubbles show the still avatar. Older apps cannot load v3. Assemble this JSON directly and run `gentle-shell-gpui --themedot validate FILE.themedot`; `create` is for static packages.

| Style field | Allowed values |
| --- | --- |
| `palette` | Object with `background`, `foreground` and `accent`, each an opaque `#RRGGBB` hex string. Choose contrasting text and background colors. |
| `bubble` | `circle` or `rounded` |
| `motion` | `off` or `subtle` |
| `chat` | `compact` or `comfortable` |

Images are limited to 2 MiB before base64 encoding and 2048 pixels per side. The loader decodes them under an allocation limit and re-encodes a PNG thumbnail within 192 × 192 pixels. Creation embeds that normalized image. No SVG, remote assets, path references, scripts, application settings or session commands are part of the format. This is not a `.gentletheme` installer.
