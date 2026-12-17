# Safety and size limits

Defences against hostile input: the no-network test, limited file reads, size caps, the diagram deadline and the SVG cost check.

- `read_limited` checks the path, opens with `O_NONBLOCK` (a file swapped
  for a FIFO cannot block the open) and checks the opened file again.

- `tests/no_network.rs` searches `src/*.rs` as text for `std::net`, so the
  sources never name it, not even for `Ipv4Addr`: `links::is_local_ipv4`
  takes the address as octets.

- Size caps (`limit_blocks`, at the end of `render`): a table over
  `MAX_TABLE_CELLS` (10,000) cells, tables after `MAX_DOCUMENT_CELLS`
  (100,000), a code block over `MAX_CODE_CARD_BYTES` (1 MiB) and code
  blocks after `MAX_CODE_CARDS` (10,000) become text in `Style::CodeBlock`
  with a note, merged with the text blocks around them: every cell and card
  is GTK widgets built on the GUI thread, while the text view takes a lot
  of text in its stride.

- Diagram layout gets `merman::OperationControl::with_deadline`
  (`graphics::DIAGRAM_DEADLINE`, 30 s); merman reports it as
  `deadline_exceeded`, shown as "took too long to lay out".

- SVG cost check before parsing (`graphics::check_path_cost`): every `d`
  attribute is walked with `svgtypes::PathParser`, each arc counted as
  kurbo's `Arc::to_cubic_beziers` would split a full turn of it at usvg's
  0.1 px tolerance (`arc_segments`, radius at least half the chord). One
  arc over `MAX_ARC_SEGMENTS` (256) or paths over `MAX_PATH_SEGMENTS`
  (8 million) are refused; embedded SVGs are checked the same way
  (`nested_svg_is_cheap`, compressed ones left out). Found by fuzzing: a
  failed allocation aborts the process, so it must never be attempted.
