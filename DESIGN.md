---
name: Prism Dark Editorial
colors:
  surface: '#151312'
  surface-dim: '#151312'
  surface-bright: '#3b3937'
  surface-container-lowest: '#100e0d'
  surface-container-low: '#1d1b1a'
  surface-container: '#211f1e'
  surface-container-high: '#2c2928'
  surface-container-highest: '#373433'
  on-surface: '#e7e1df'
  on-surface-variant: '#d0c4be'
  inverse-surface: '#e7e1df'
  inverse-on-surface: '#32302f'
  outline: '#998f8a'
  outline-variant: '#4d4541'
  surface-tint: '#c6c6c7'
  primary: '#c6c6c7'
  on-primary: '#2f3131'
  primary-container: '#121414'
  on-primary-container: '#7d7e7f'
  inverse-primary: '#5d5f5f'
  secondary: '#c9c6c4'
  on-secondary: '#31302f'
  secondary-container: '#484745'
  on-secondary-container: '#b7b5b3'
  tertiary: '#c6c6c7'
  on-tertiary: '#2f3131'
  tertiary-container: '#121414'
  on-tertiary-container: '#7d7e7f'
  error: '#ffb4ab'
  on-error: '#690005'
  error-container: '#93000a'
  on-error-container: '#ffdad6'
  primary-fixed: '#e2e2e2'
  primary-fixed-dim: '#c6c6c7'
  on-primary-fixed: '#1a1c1c'
  on-primary-fixed-variant: '#454747'
  secondary-fixed: '#e5e2e0'
  secondary-fixed-dim: '#c9c6c4'
  on-secondary-fixed: '#1c1b1a'
  on-secondary-fixed-variant: '#484745'
  tertiary-fixed: '#e2e2e2'
  tertiary-fixed-dim: '#c6c6c7'
  on-tertiary-fixed: '#1a1c1c'
  on-tertiary-fixed-variant: '#454747'
  background: '#151312'
  on-background: '#e7e1df'
  surface-variant: '#373433'
typography:
  display-lg:
    fontFamily: EB Garamond
    fontSize: 3.5rem
    fontWeight: '400'
    lineHeight: 4rem
    letterSpacing: -0.02em
  display-lg-mobile:
    fontFamily: EB Garamond
    fontSize: 2.25rem
    fontWeight: '400'
    lineHeight: 2.75rem
    letterSpacing: -0.015em
  display-md:
    fontFamily: EB Garamond
    fontSize: 2.5rem
    fontWeight: '400'
    lineHeight: 3rem
    letterSpacing: -0.015em
  display-md-mobile:
    fontFamily: EB Garamond
    fontSize: 1.875rem
    fontWeight: '400'
    lineHeight: 2.25rem
    letterSpacing: -0.01em
  headline-lg:
    fontFamily: EB Garamond
    fontSize: 2rem
    fontWeight: '400'
    lineHeight: 2.5rem
    letterSpacing: -0.01em
  headline-md:
    fontFamily: EB Garamond
    fontSize: 1.5rem
    fontWeight: '400'
    lineHeight: 2rem
    letterSpacing: '0'
  headline-sm:
    fontFamily: EB Garamond
    fontSize: 1.25rem
    fontWeight: '400'
    lineHeight: 1.75rem
    letterSpacing: '0'
  body-lg:
    fontFamily: Inter
    fontSize: 1.125rem
    fontWeight: '300'
    lineHeight: 1.75rem
    letterSpacing: 0.01em
  body-md:
    fontFamily: Inter
    fontSize: 0.9375rem
    fontWeight: '300'
    lineHeight: 1.5rem
    letterSpacing: 0.015em
  body-sm:
    fontFamily: Inter
    fontSize: 0.8125rem
    fontWeight: '400'
    lineHeight: 1.25rem
    letterSpacing: 0.015em
  label-lg:
    fontFamily: Inter
    fontSize: 0.875rem
    fontWeight: '500'
    lineHeight: 1.25rem
    letterSpacing: 0.04em
  label-md:
    fontFamily: Inter
    fontSize: 0.75rem
    fontWeight: '500'
    lineHeight: 1rem
    letterSpacing: 0.06em
  label-sm:
    fontFamily: Inter
    fontSize: 0.6875rem
    fontWeight: '600'
    lineHeight: 0.875rem
    letterSpacing: 0.08em
rounded:
  sm: 0.5rem
  DEFAULT: 1rem
  md: 1.5rem
  lg: 2rem
  xl: 3rem
  full: 9999px
spacing:
  gutter: 1.5rem
  margin: 2rem
  space-xs: 0.25rem
  space-sm: 0.5rem
  space-md: 1rem
  space-lg: 1.5rem
  space-xl: 2.5rem
---

## Brand & Style

This design system channels the refined precision of haute-couture dark interfaces—drawing aesthetic parallels to high-end creative studios, gallery archives, and modern generative media tools. It merges the gravitas of print editorial publishing with the sleek utility of next-generation digital interfaces.

### Core Character & Atmosphere
- **Aura**: Nocturnal, bespoke, cinematic, and authoritative.
- **Tone**: Understated luxury. Avoid glossy visual clutter or garish neons in favor of deep obsidian depths, tactile hairline frames, and diffuse, low-luminosity chromatic auras.
- **Emotional Response**: Evokes focused concentration, craftsmanship, curated exclusivity, and reverence for artistic content.

### Aesthetic Foundation
The aesthetic is built upon an **Editorial Minimalist & Atmospheric Translucency** hybrid:
1. **Architectural Obsidian**: Surfaces rely on warm stone charcoal tones rather than cold digital blacks, preventing harsh contrast fatigue.
2. **Subtle Atmospheric Vignettes**: Atmospheric ambient light orbs (diffused lavender, pale peach, and muted mint) drift across deep canvas layers behind cards to suggest dimensionality and organic vitality without competing with focal media.
3. **Hairstroke Precision**: 1px micro-borders and subtle contrast separations provide tactile framing akin to premium archival mount boards.

## Colors

The palette is anchored in warm-toned carbon blacks and architectural stone hues, illuminated by crisp warm-white ink and balanced with ethereal atmospheric accents.

### Canvas & Surface Hierarchy
- **Canvas Root**: `#151312` (Warm obsidian black; the app background, `basalt-900` / `background`).
- **Sub-canvas / Recessed**: `#181514` (Deeper ground for gutters and bays, `basalt-850`).
- **Surface Level 1 (Cards, panels)**: `#1c1917` (Rich volcanic stone, `basalt-800`; `surface` is `#1d1b1a`).
- **Surface Level 2 (Elevated, flyouts, hover targets)**: `#23201e` (Warm illuminated obsidian, `basalt-750`; `surfaceHover` is `#262423`).
- **Hairline Borders**: `#292524` (Subtle boundary), ramping to `#474745` for active/hover states.

### Ink & Typography
- **Primary Ink**: `#f5f5f4` (Crisp warm alabaster for displays, headers, and high-emphasis reading).
- **Secondary Ink**: `#a8a29e` (Muted warm stone for body copy, secondary metadata, and quiet framing).
- **Tertiary / Subdued**: `#78716c` (Captions, inactive icons, timestamps).

### Atmospheric Glow Orbs (Ambient Accents)
These diffuse chromatic gradients are applied strictly as backdrop elements at massive blur radii (120px–180px) and low opacity (6%–12%):
- **Ethereal Mint**: `#2dd4bf` (Faint bioluminescence, used for operational readiness or gentle focus).
- **Dusk Lavender**: `#818cf8` (Creative intelligence, voice synthesis status, high-culture markers).
- **Sunken Peach**: `#f97316` (Warm human interaction, audio timeline playheads, tactile highlights).

## Typography

The typographical cadence balances literary gravitas with microscopic precision:

- **Display & Headlines (EB Garamond)**: Set at delicate natural weights (regular/300-400), headlines carry bookish sophistication and historical depth. Line heights are disciplined and tight, avoiding excessive vertical bulk.
- **Body & Functional Typography (Inter)**: Built with conscious letter spacing (`letterSpacing: 0.01em` to `0.015em`) and light 300-400 weights. This eliminates digital clutter, maintains pristine legibility across high-density obsidian canvases, and delivers an architectural, technical aura.
- **Labels & Micro-copy**: Employs uppercase or deliberate slight tracking (`0.04em` to `0.08em`) to act as refined museum captions or gallery indices.

## Layout & Spacing

The layout is grounded in an asymmetrical, editorial column structure designed to showcase media assets, waveforms, and visual compositions with museum-grade breathing space.

### Grid Architecture
- **Desktop (1280px and above)**: 12-column fluid grid, `2rem` (32px) margins, `1.5rem` (24px) gutters. Wide columns allow content to sit in majestic isolation, flanked by structural gutters.
- **Tablet (768px – 1279px)**: 8-column layout, `1.5rem` margins, `1rem` gutters.
- **Mobile (below 768px)**: 4-column layout, `1rem` margins, `0.75rem` gutters. Display typography collapses to mobile-specific tokens to preserve line balance.

### Spacing Principles
- Generous outer section margins contrast with dense, mathematically disciplined inner component padding.
- Structural elements align strictly to modular increments of `0.25rem` (4px). Empty layout gaps prioritize vertical rhythm, keeping narrative text groups unified while setting them well apart from controls.

## Elevation & Depth

Rather than conventional drop shadows, visual depth is sculpted through **tonal progression, backlighting, and hairline precision**.

### Atmospheric Layers
1. **Under-Canvas Orbs**: Beneath the UI plane sit radial gradient blur layers (400px–600px width, 120px blur, 8% opacity in mint, lavender, and peach). These create depth behind dark panes without illuminating the entire screen.
2. **Surface Elevation (Tiers)**:
   - *Ground (0)*: `#151312` with no borders.
   - *Resting Card (1)*: `#1c1917` with a 1px border of `#292524`.
   - *Elevated Card / Modal (2)*: `#23201e` with a 1px border of `#474745` and a faint tinted ambient drop shadow (`0 20px 40px -15px rgba(0, 0, 0, 0.7)`).
3. **Frosted Translucency (Overlays & Floating Bars)**:
   - Navigation and control bars use an elevated glass surface: `rgba(28, 25, 23, 0.8)` paired with `backdrop-filter: blur(16px)` and a subtle `rgba(255, 255, 255, 0.05)` top hairline highlight.

## Shapes

The design system employs an intentional contrast between **crisp, architectural rectilinear frames** and **fully pill-shaped interactive elements**:

- **Panels, Cards, and Display Frames**: Softly framed with refined architectural corners (`rounded-lg` / 1rem) that mirror physical passe-partout mount boards and high-end audio racks.
- **Interactive Controls (Buttons, Badges, Chips, Search Inputs)**: Fully curved pill geometries (`rounded-full` / 9999px) provide smooth touch and click targets that contrast against structural card grids.

## Components

### Buttons
- **Primary Action**: Pill-shaped (`rounded-full`), `#f5f5f4` fill with `#0c0a09` typography. Provides undeniable contrast on dark canvases. Hover brings subtle luminescence via a `0 0 20px rgba(245, 245, 244, 0.2)` bloom.
- **Secondary Action**: Pill-shaped, transparent interior, wrapped in a 1px hairline border (`#474745`) with `#f5f5f4` ink. On hover, background shifts to `#24201d` with border transition to `#a8a29e`.
- **Ghost Action**: Pill-shaped, zero border, `#a8a29e` text, transitioning to `#f5f5f4` text with `#1c1917` background fill on hover.

### Badges & Chips
- **Status & Attribute Badges**: Pill-shaped, minimal padding (`py-1 px-3`), text in `label-sm`. Backgrounds are low-luminosity tints of volcanic stone (`#23201e`) framed by `#292524`.
- **Atmospheric Glowing Indicator**: A 6px glowing micro-orb rendered in mint (`#2dd4bf`), lavender (`#818cf8`), or peach (`#f97316`) positioned adjacent to status text.

### Cards & Media Frames
- Constructed on `#1c1917` with a 1px uniform border in `#292524`. Internal padding conforms to `space-lg` (24px).
- Images and media viewports inside cards sit flush or with a uniform 8px inset border, maintaining sharp 12px internal radii.
- Interactive cards transition to a `#23201e` surface with border lightened to `#474745` under a 200ms ease curve.

### Input Fields & Controls
- **Text Inputs**: Pill-shaped or subtle rounded rects (`0.75rem`). Background `#181514`, border `#292524`, text `#f5f5f4`, placeholder `#78716c`. On focus: border shifts cleanly to `#d6d3d1` with no aggressive default browser rings.
- **Checkboxes & Radios**: 16px square or circular toggles in `#181514` with a 1px border in `#474745`. Active selection fills with `#f5f5f4` and displays obsidian checkmarks/dots.

### Lists & Row Items
- Divided by 1px warm horizontal lines (`#292524`). Row items feature generous vertical padding (`space-md` / 16px) with title in serif (`headline-sm`) and metadata tracked out in Inter (`body-sm`, `#a8a29e`).
- Hover state softly illuminates the entire row with `#1c1917`.
