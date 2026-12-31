{% set cvs_ours = design.theme in cvstudio_ours %}
{% set cvs_band = design.theme in ["studio", "aurora"] %}
{% set cvs_pre %}{% include "typst/Preamble.j2.typ" %}{% endset %}
{% if cvs_ours %}
{#- Text in the accent colour darkened until it reads on white; on a band,
    the name and contact line in whichever of white or black reads on it;
    the headline, if coloured, readable too. Set in RenderCV's own parameters,
    which its headings read. -#}
{% set cvs_pre = cvstudio_swap(cvs_pre, "colors-section-titles", cvstudio_readable(design.colors.section_titles)) %}
{% set cvs_pre = cvstudio_swap(cvs_pre, "colors-links", cvstudio_readable(design.colors.links)) %}
{% if cvs_band %}
{% set cvs_ink = cvstudio_band_ink(design.colors.section_titles) %}
{% set cvs_pre = cvstudio_swap(cvs_pre, "colors-name", cvs_ink) %}
{% set cvs_pre = cvstudio_swap(cvs_pre, "colors-headline", cvs_ink) %}
{% set cvs_pre = cvstudio_swap(cvs_pre, "colors-connections", cvs_ink) %}
{% else %}
{% set cvs_pre = cvstudio_swap(cvs_pre, "colors-headline", cvstudio_readable(design.colors.headline)) %}
{% endif %}
{% endif %}
{% if design.theme == "sidebar" %}
// Sidebar: the tint behind the right-hand column, on every page, set before
// RenderCV's own page setup, which then makes room for it.
#show: doc => { set page(background: place(right + top, rect(width: {{ design.page.right_margin }} + 5.8cm, height: 100%, fill: {{ design.colors.section_titles.as_rgb() }}.lighten(91%)))); doc }
{% set cvs_pre = cvstudio_swap(cvs_pre, "page-right-margin", design.page.right_margin ~ " + 6.2cm") %}
{% elif design.theme == "duo" %}
{#- Duo: no tint, the right-hand column beside the main one. -#}
{% set cvs_pre = cvstudio_swap(cvs_pre, "page-right-margin", design.page.right_margin ~ " + 7cm") %}
{% elif design.theme == "editorial" %}
// Editorial: a slim accent stripe down the left edge of every page.
#show: doc => { set page(background: place({{ "right" if locale.is_rtl else "left" }} + top, rect(width: 0.55cm, height: 100%, fill: {{ design.colors.section_titles.as_rgb() }}))); doc }
{% endif %}
{{ cvs_pre }}

// CV Studio: contact icons drawn as pictures, not font characters, so an
// ATS reads only the text beside them.
{% set cvs_ic = (cvstudio_band_ink(design.colors.section_titles) if cvs_band else design.colors.connections.as_hex()) %}
#let cvstudio-icons = (
{% for name in ["envelope", "phone", "whatsapp", "location-dot", "link", "linkedin", "github", "x-twitter", "calendar"] %}
  "{{ name }}": bytes("{{ cvstudio_icon(name, cvs_ic)|replace('"', '\\"') }}"),
{% endfor %}
)
#let connection-with-icon(icon-name, body) = [
  #box(baseline: 0.13em, image(cvstudio-icons.at(icon-name, default: cvstudio-icons.at("link")), format: "svg", height: 0.85em))#h(0.12cm)#box[#body]
]
{% if design.section_titles.type != "moderncv" %}

// CV Studio: an entry's place and dates are written into the PDF right after
// its first line, where they are read, and not after its last bullet, where
// RenderCV's right-hand column puts them: an ATS reads a PDF in the order it
// was written. They print where they did: drawn from inside the main column,
// with the right-hand one kept as wide and as tall as it was.
#let cvstudio-late = (regular: regular-entry, education: education-entry)
#let cvstudio-early(main, side) = {
  let aside = place(top + {{ "left" if locale.is_rtl else "right" }},
    dx: {{ "-" if locale.is_rtl else "" }}({{ design.entries.date_and_location_width }} + {{ design.entries.space_between_columns }}),
    box(width: {{ design.entries.date_and_location_width }}, align({{ design.typography.date_and_location_column_alignment }}, side)))
  // A space back at the top: the first bullet may stand level with the dates,
  // and would be read as one word with them.
  aside += place(top + {{ "right" if locale.is_rtl else "left" }}, sym.space.nobreak)
  if not main.has("children") { return main + parbreak() + aside }
  let c = main.children
  let begun = false
  for (i, x) in c.enumerate() {
    if x == [ ] or x == parbreak() {
      if begun and x == parbreak() { return c.slice(0, i + 1).join() + aside + c.slice(i).join() }
    } else { begun = true }
  }
  main + parbreak() + aside
}
#let cvstudio-blank(x) = repr(x) == "[ ]" or x == [] or x == none
#let regular-entry(main, side, ..rest) = if cvstudio-blank(main) or cvstudio-blank(side) {
  (cvstudio-late.regular)(main, side, ..rest)
} else {
  (cvstudio-late.regular)(cvstudio-early(main, side), hide(side), ..rest)
}
#let education-entry(main, side, ..rest) = if cvstudio-blank(main) or cvstudio-blank(side) {
  (cvstudio-late.education)(main, side, ..rest)
} else {
  (cvstudio-late.education)(cvstudio-early(main, side), hide(side), ..rest)
}
{% endif %}
{% if cvs_ours %}
// A field passed as #f[ FIELD ] (spaced, so RenderCV can drop a missing
// field without eating the call): without its spaces, or none if empty.
#let cvx-trim(b) = {
  if b == [ ] or b == [] { return none }
  if not b.has("children") { return b }
  let c = b.children
  while c.len() > 0 and c.first() == [ ] { c = c.slice(1) }
  while c.len() > 0 and c.last() == [ ] { c = c.slice(0, -1) }
  if c.len() == 0 { none } else { c.join() }
}
{% include design.theme ~ "/Theme.j2.typ" %}
{% endif %}
