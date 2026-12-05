---
version: alpha
name: "Ringus"
description: "Pixels and fire colors on black. A ring of lit pixels holds the files."
colors:
  background: "#0B0908"
  panel: "#1A1210"
  text: "#FFF1C9"
  text-quiet: "#C9B08F"
  primary: "#FFC65C"
  secondary: "#F5803E"
  decoration-red: "#D6452B"
  decoration-ember: "#7E1F18"
typography:
  title: { fontFamily: "Pixelify Sans", fontSize: 30px, fontWeight: 600 }
  section: { fontFamily: "Pixelify Sans", fontSize: 20px, fontWeight: 600 }
  body: { fontFamily: "system-ui", fontSize: 15px, lineHeight: 1.45 }
rounded: { none: 0px }
spacing: { small: 8px, medium: 20px, large: 32px }
components:
  button-primary: { backgroundColor: "{colors.primary}", textColor: "{colors.background}", rounded: "{rounded.none}" }
---

# Design System — Ringus

## Overview
A desktop app for PDF files, for persons without technical knowledge. The ring is the only strong visual element. All other parts are quiet.

## Colors
- **Exception, approved by the user**: the app has only a dark theme. There is no theme switch.
- Use `decoration-red` and `decoration-ember` only for pixels. Their contrast is too low for text and controls.
- Errors use `secondary` and always have text.

## Typography
- Use Pixelify Sans (OFL-1.1, `src/fonts/`) for titles, the main button and **all the text in the center of the ring, in all the states**. It contains ñ, á, ¿ and ¡.
- The digits come from Silkscreen (OFL-1.1), because 2, 5 and 8 look the same in Pixelify Sans.
- The text in the ring is 16 px or more. Remove the middle of a long file name, but keep the extension. The tooltip and the accessible name have the full name.
- Use the system font for all other text. It also replaces the characters that the pixel font does not have.

## Layout
- The ring and the two columns of families are in the vertical center of the window. The header and the footer do not move them.
- macOS: the window has no title bar. The three buttons of the window are at the top left, and the name Ringus is next to them.
- A tool has its files and pages on the left, and its options on the right. Below 760 px, there is one column.
- The mini window is 360 × 440 px. The best tool is the largest button.
- The design sizes are 1100 × 720 and 800 × 600. The layout must work from 320 px.
- The tool screen and the ring editor are in the center of the window, with a maximum width of 1160 px. On macOS, their content starts below the three buttons of the window.

## Elevation & Depth
There are no soft shadows. Use `panel` to separate areas.

## Shapes
- All shapes are squares. Buttons have a step of 4 px at each corner.
- The icon is a page in a ring of fire, on a black squircle (`public/icon.svg`).
- The icons are our own pixel icons, made with `clip-path` (`src/base.css`). The button around an icon has the accessible name.

## Components
- **Ring**: the full ring burns in all the states. Only during a task, the part that burns shows the progress. The fire grows when files are above the window.
- **Tools for the files**: Rust selects them and their order. The first one is highlighted, and the first three have a number.
- **Main button**: it follows the pointer by a maximum of 8 px. There is one on each screen.
- **Settings**: a gear opens a panel above the home screen. It has a sidebar with sections, and rows with the name at the left and the control at the right. Only the fire shines through it. A change applies immediately.
- **Switch**: it lights up like an ember.
- **Page grid**: each action works with the pointer and with the keyboard.
- **Errors**: each error has one button with the next step.
- **My Rings**: a family of the home screen with the saved chains of tools ("rings"). Its name is "My Rings" in all the languages (decision of the user). In Spanish, a saved chain is a "ring"; the fire ring of the window is an "anillo".
- **Files of a tool that joins them**: a grid of cards with the thumbnail of the first page, the position and the short name, as in iLovePDF. The user moves a card with the pointer or with its buttons. A locked PDF shows a lock until the app has its password. Other tools show a simple list, because the order is not important.

## Motion
- The fire moves while the window is visible. Limits: 12 frames each second, no work when the document is hidden, and no new memory in each frame.
- The settings stop the fire in the two windows. There is no pause button on the ring (decision of the user). With `prefers-reduced-motion`, the fire is a still image.
- The fire must not flash (WCAG 2.3.1). A test measures it.
- All other elements move only after an action of the user.

## Do's and Don'ts
- **Do**: use the pixel font only for short text.
- **Do not**: make a spiral of pixels. The reference of the user had that shape.
