import Foundation

public enum PreviewPerimeter {

  public static func blockEverythingExcept(_ host: String) -> String {
    let safe = host.filter { $0.isLetter || $0.isNumber || $0 == "." || $0 == "-" }
    let pattern = safe.replacingOccurrences(of: ".", with: "\\\\.")
    return """
      [{"trigger":{"url-filter":".*"},"action":{"type":"block"}},\
      {"trigger":{"url-filter":"^(https?|wss?)://([^/]+\\\\.)?\(pattern)(:[0-9]+)?/"},\
      "action":{"type":"ignore-previous-rules"}}]
      """
  }
}
