---
title: Image Inspector
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Image Inspector

Open an image in a tab: the picture, its size, its colours, how much of it is transparent and what the file says of itself. Compare two images side by side. This is the bundled extension **Image Inspector** (`sorite.image-inspector`). It is off at first: switch it on in **Extensions**.

<ThemedImage
  alt="The tab of a PNG image: its size, colours, transparency and metadata on the left, the picture over small squares on the right, and below it how much is transparent"
  sources={{
    light: useBaseUrl('/img/docs/guides/image-inspector/picture-light.png'),
    dark: useBaseUrl('/img/docs/guides/image-inspector/picture-dark.png'),
  }}
/>

## Open an image

Open the file in the Project window or with **Go to File**. While the extension is off, an image opens as it did before.

An SVG file opens as text, since you may want to edit it. Run **Inspect Image** to see it drawn.

| Format | Size, colours, metadata | Picture |
|---|---|---|
| PNG, and APNG | Yes | Yes. Of an animation, the picture that other viewers show when they cannot play it |
| BMP, ICO, CUR | Yes | Yes, each size of an icon |
| SVG | Yes | Yes, when it uses only [what an icon pack may use](./extension-authoring.md) |
| JPEG, GIF, WebP | Yes, with the number of frames and the length of an animation | Not yet |

## Look closely

| Do | With the mouse | Key |
|---|---|---|
| Show all of it | **Fit** | `0` |
| One pixel of the screen for each of the picture | **Actual Size** | `1` |
| Larger, smaller | **Zoom In**, **Zoom Out**, or the wheel with `Ctrl` | `+`, `-` |
| Move it | Drag, or the wheel | Arrow keys |

The keys work after a click on the picture. Hold the pointer over a pixel to read its place and its colour.

Choose **Checks**, **Light** or **Dark** for what lies under the transparent parts. An icon that looks right on white can vanish on a dark page.

## Metadata

The left side lists what the file says: colour profile, resolution, and for a photo the camera and its settings.

Some values can name a place or a person: where a photo was taken, its author, the camera's serial number. Sorite says how many there are, and shows them only when you open **Place and person**. **Copy Details** copies the rest, without them.

:::note
Sorite does not change the file. The values are still in it, and whoever gets the file can read them.
:::

## Compare two images

Open one image, choose **Compare With…** and name the other.

<ThemedImage
  alt="Two versions of a badge side by side: above them the differences of their colours, size and metadata, and how many pixels differ"
  sources={{
    light: useBaseUrl('/img/docs/guides/image-inspector/compared-light.png'),
    dark: useBaseUrl('/img/docs/guides/image-inspector/compared-dark.png'),
  }}
/>

Above the pictures you see what differs in size, colours and metadata. **Both** shows the two pictures, which zoom and move together. **Differences** marks where their pixels differ. Two fully transparent pixels count as the same, whatever colour lies under them. Pictures of different sizes are shown side by side, but their pixels are not compared.

## Limits

- Files up to 64 MiB and 100 million pixels. A picture of more than 8 million pixels is drawn smaller, and the tab says so.
- A photo that the camera marked as turned is drawn as it is stored. Its metadata say how it should be turned.
- Colours are shown as they are in the file. A colour profile is named, not applied.
- The image must be in an open folder.
- Nothing is fetched: an SVG that names another file or an address is not drawn.
