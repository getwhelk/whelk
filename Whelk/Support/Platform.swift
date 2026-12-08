import SwiftUI

#if canImport(UIKit)
  import UIKit
#elseif canImport(AppKit)
  import AppKit
#endif

enum Clipboard {
  static func copy(_ string: String) {
    #if os(iOS)
      UIPasteboard.general.string = string
    #else
      NSPasteboard.general.clearContents()
      NSPasteboard.general.setString(string, forType: .string)
    #endif
  }
}

extension View {
  @ViewBuilder func inlineNavigationTitle() -> some View {
    #if os(iOS)
      navigationBarTitleDisplayMode(.inline)
    #else
      self
    #endif
  }

  @ViewBuilder func urlKeyboard() -> some View {
    #if os(iOS)
      keyboardType(.URL)
    #else
      self
    #endif
  }

  @ViewBuilder func numberPadKeyboard() -> some View {
    #if os(iOS)
      keyboardType(.numberPad)
    #else
      self
    #endif
  }

  @ViewBuilder func noAutocapitalization() -> some View {
    #if os(iOS)
      textInputAutocapitalization(.never)
    #else
      self
    #endif
  }

  @ViewBuilder func iOSNewChatShortcut() -> some View {
    #if os(iOS)
      keyboardShortcut("n", modifiers: .command)
    #else
      self
    #endif
  }
}

extension ToolbarItemPlacement {
  static var leading: ToolbarItemPlacement {
    #if os(iOS)
      .topBarLeading
    #else
      .navigation
    #endif
  }
}
