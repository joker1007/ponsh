-- A terminal has no font for code: what is code in a paragraph is bold in a manual page.
function Code(code)
  return pandoc.Strong(pandoc.Str(code.text))
end
