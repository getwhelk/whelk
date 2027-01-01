import Markdown
import SwiftUI

struct MarkdownView: View {
  let text: String

  @State private var cache = MarkdownRenderCache()

  var body: some View {
    MarkdownBlocksView(blocks: cache.blocks(for: preprocessText(text)))
  }

  /// Preprocess text to convert enhanced markdown syntax
  private func preprocessText(_ text: String) -> String {
    var processedText = text

    // Convert task lists from Markdown-style to Unicode
    processedText = processedText.replacingOccurrences(
      of: "- \\[ \\]",
      with: "☐ ",
      options: .regularExpression
    )
    processedText = processedText.replacingOccurrences(
      of: "- \\[x\\]",
      with: "☑ ",
      options: .regularExpression
    )

    return processedText
  }
}

struct MarkdownBlocksView: View {
  let blocks: [any BlockMarkup]

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      ForEach(blocks.indices, id: \.self) { index in
        MarkdownBlockView(block: blocks[index])
      }
    }
  }
}

private struct MarkdownBlockView: View {
  let block: any BlockMarkup

  var body: some View {
    switch block {
    case let paragraph as Paragraph:
      SwiftUI.Text(InlineRenderer.render(paragraph.inlineChildren))
        .lineSpacing(5)
        .textSelection(.enabled)
        .fixedSize(horizontal: false, vertical: true)
    case let heading as Heading:
      SwiftUI.Text(InlineRenderer.render(heading.inlineChildren))
        .font(font(forHeadingLevel: heading.level))
        .bold()
        .textSelection(.enabled)
    case let codeBlock as CodeBlock:
      CodeBlockView(
        code: codeBlock.code.trimmingCharacters(in: .newlines),
        language: codeBlock.language
      )
    case let quote as BlockQuote:
      HStack(alignment: .top, spacing: 10) {
        RoundedRectangle(cornerRadius: 2)
          .fill(WhelkColor.hairline)
          .frame(width: 3)
        MarkdownBlocksView(blocks: Array(quote.blockChildren))
      }
    case let list as UnorderedList:
      VStack(alignment: .leading, spacing: 6) {
        ForEach(Array(list.listItems).indices, id: \.self) { index in
          HStack(alignment: .firstTextBaseline, spacing: 8) {
            SwiftUI.Text("•").foregroundStyle(WhelkColor.secondary)
            MarkdownBlocksView(blocks: Array(Array(list.listItems)[index].blockChildren))
          }
        }
      }
    case let list as OrderedList:
      VStack(alignment: .leading, spacing: 6) {
        ForEach(Array(list.listItems).indices, id: \.self) { index in
          HStack(alignment: .firstTextBaseline, spacing: 8) {
            SwiftUI.Text("\(index + Int(list.startIndex)).")
              .foregroundStyle(WhelkColor.secondary)
              .monospacedDigit()
            MarkdownBlocksView(blocks: Array(Array(list.listItems)[index].blockChildren))
          }
        }
      }
    case is ThematicBreak:
      Divider()
    case let table as Markdown.Table:
      MarkdownTableView(table: table)
    case let html as HTMLBlock:
      SwiftUI.Text(html.rawHTML)
        .font(WhelkFont.mono(.callout))
        .foregroundStyle(WhelkColor.secondary)
    default:
      SwiftUI.Text(block.format())
        .textSelection(.enabled)
    }
  }

  private func font(forHeadingLevel level: Int) -> Font {
    switch level {
    case 1: WhelkFont.system(.title2)
    case 2: WhelkFont.system(.title3)
    case 3: WhelkFont.system(.headline)
    default: WhelkFont.system(.subheadline)
    }
  }
}

private struct MarkdownTableView: View {
  let table: Markdown.Table

  var body: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
        GridRow {
          ForEach(Array(table.head.cells).indices, id: \.self) { index in
            SwiftUI.Text(InlineRenderer.render(Array(table.head.cells)[index].inlineChildren))
              .bold()
          }
        }
        Divider()
        ForEach(Array(table.body.rows).indices, id: \.self) { rowIndex in
          GridRow {
            ForEach(Array(Array(table.body.rows)[rowIndex].cells).indices, id: \.self) {
              cellIndex in
              SwiftUI.Text(
                InlineRenderer.render(
                  Array(Array(table.body.rows)[rowIndex].cells)[cellIndex].inlineChildren)
              )
            }
          }
        }
      }
      .padding(.vertical, 4)
    }
  }
}

@MainActor
enum InlineRenderer {
  struct Style {
    var bold = false
    var italic = false
    var code = false
    var strikethrough = false
    var link: URL?
  }

  static func render(_ children: some Sequence<any InlineMarkup>) -> AttributedString {
    render(children, style: Style())
  }

  private static func render(_ children: some Sequence<any InlineMarkup>, style: Style)
    -> AttributedString
  {
    var result = AttributedString()
    for child in children {
      result += render(child, style: style)
    }
    return result
  }

  private static func render(_ markup: any InlineMarkup, style: Style) -> AttributedString {
    switch markup {
    case let text as Markdown.Text:
      return styled(MathTokenizer.render(text.string), style)
    case let strong as Strong:
      var next = style
      next.bold = true
      return render(strong.inlineChildren, style: next)
    case let emphasis as Emphasis:
      var next = style
      next.italic = true
      return render(emphasis.inlineChildren, style: next)
    case let code as InlineCode:
      var next = style
      next.code = true
      return styled(code.code, next)
    case let strikethrough as Strikethrough:
      var next = style
      next.strikethrough = true
      return render(strikethrough.inlineChildren, style: next)
    case let link as Markdown.Link:
      var next = style
      next.link = link.destination.flatMap(URL.init(string:))
      return render(link.inlineChildren, style: next)
    case let image as Markdown.Image:
      var next = style
      next.italic = true
      return styled("[image: \(image.plainText)]", next)
    case is SoftBreak:
      return AttributedString(" ")
    case is LineBreak:
      return AttributedString("\n")
    case let html as InlineHTML:
      return styled(html.rawHTML, style)
    default:
      return AttributedString(markup.format())
    }
  }

  private static func styled(_ string: String, _ style: Style) -> AttributedString {
    var attributed = AttributedString(string)
    var font = style.code ? WhelkFont.mono(.body) : WhelkFont.system(.body)
    if style.bold {
      font = font.bold()
    }
    if style.italic {
      font = font.italic()
    }
    attributed.font = font
    if style.code {
      attributed.backgroundColor = WhelkColor.surface
    }
    if style.strikethrough {
      attributed.strikethroughStyle = .single
    }
    if let link = style.link {
      attributed.link = link
      attributed.underlineStyle = .single
    }
    return attributed
  }
}
