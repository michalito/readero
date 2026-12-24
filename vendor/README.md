# Pinned dependencies

`papers-document` and `papers-view` are the Rust bindings (including
their `sys` crates) from GNOME Papers 50.2, commit
`785ca168a98945f59d62308d664888c503ecf8ac`. Their workspace dependency paths are
supplied by the Readero root manifest. Native libraries remain system
dependencies. See `PAPERS-COPYING` and the binding package license declarations.
Three small additions reach fields that upstream's bindings keep to themselves;
the generated files are untouched:

- `Rectangle::from_coordinates` in `papers-document/src/rectangle.rs`,
- the fields of a match in `papers-document/src/find_rectangle.rs`,
- `ViewSelection::style` in `papers-view/src/view_selection.rs`.

`assets/foliate` contains the EPUB, CFI and paginator modules from foliate-js,
commit `78914aef4466eb960965702401634c2cb348e9b1`, with its MIT license.
It is used only through `assets/publication.js` and `assets/paged.js`; everything
else in `assets/` is Readero's own. Two local patches are kept small on purpose:

- `paginator.js` accepts standalone SVG documents, which have no body.
- `epub.js` percent-decodes a resource name once, where it is resolved. Upstream
  decodes it up to three times, so a literal `%` in a name lost the contents.

Update each group deliberately and run the renderer qualification suite;
neither upstream's crate version alone nor its development branch is a pin.
