# Formulas, diagrams and fonts

mathra and merman quirks, which font draws what, font loading, and rendering timings.

- mathra returns `Ok` for LaTeX it does not understand: an unknown command
  such as `\notacommand` becomes transparent (invisible) text, not an error.
  A passing test therefore does not prove a formula looks right; check new
  math visually (see "Checking graphics visually" in `testing-and-tooling.md`).

- In mhchem `\pu{}`, write the degree sign directly (`\pu{100 °C}`);
  `\pu{100 ^\circ C}` draws a spaced-out ring operator ("100 ∘ C").

- merman sizes each diagram label as a nested `<svg>` with
  `overflow:hidden`, while resvg draws the text with whatever system font
  `sans-serif` resolves to. With merman's default (deterministic) text
  estimates, a wider real font clipped labels ("Appliance" drawn as
  "ppliand"). Fixed in 0.4.0 by merman's `native-fonts` feature, measuring
  with exactly the font files of the family `pick_family` chose (`font_files`);
  merman's own `with_system_fonts(true)` may pick a different family than
  ours and is not used. The unit test `labels_fit_their_boxes` checks every
  label box against resvg's drawn width. Diagram sizes therefore depend on
  the installed fonts. Cost: about 20-30% more time per diagram layout,
  some tens of ms to load the fonts once, +1.8 MB stripped binary.

- Which font draws what: body text, headings, lists and table cells use the
  GTK UI font (`gtk-font-name`: Adwaita Sans on GNOME 48, Cantarell before);
  inline code, code cards and the fallback sources use fontconfig's
  `monospace`; math and chemistry use STIX Two Math, built into mathra and
  drawn as outlines (identical everywhere); diagrams ask for
  `"Recursive Variable", arial, sans-serif`, which resolves to the first
  installed of Adwaita Sans, Cantarell, Noto Sans, DejaVu Sans, Liberation
  Sans, Inter (`pick_family`), at merman's own sizes (zoomed).

- Timings (release build, 12 CPUs, a generated document of 300 graphics:
  280 formulas, 20 flowcharts): rendering them one after another took about
  1.1 s, which 0.3.0 waited for before showing anything; the worker pool
  takes about 0.22 s in total, and the first section's graphics arrive
  within about 10 ms. Rasterizing dominates, not diagram layout: re-rendering
  everything at another zoom with every layout cached still took about
  1.05 s serially. In debug builds everything is several times slower.

- Fonts: resvg's `memmap-fonts` is off, so a font file truncated by
  another program cannot crash the viewer with SIGBUS. Without it fontdb
  re-reads a face's whole file each time it is used, which made text and
  diagram rendering about 10% slower; `graphics::font_setup` reads the
  files of the text family into memory once (`preload_files`, replacing
  their faces with `Source::Binary`), which is faster than mapping was
  (`family_files` keeps their paths for merman's text measurement).
