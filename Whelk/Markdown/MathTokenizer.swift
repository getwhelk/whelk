import Foundation

enum MathTokenizer {
  static func render(_ text: String) -> String {
    guard text.contains("$") else { return text }
    let chars = Array(text)
    let n = chars.count
    var out = ""
    var i = 0
    while i < n {
      if chars[i] == "\\", i + 1 < n, chars[i + 1] == "$" {
        out.append("$")
        i += 2
        continue
      }
      if chars[i] == "$" {
        if i + 1 < n, chars[i + 1] == "$",
          let close = closingIndex(chars, open: i + 2, delimiter: "$")
        {
          out += mapLatex(String(chars[(i + 2)..<close]))
          i = close + 2
          continue
        } else if let close = inlineClosingIndex(chars, open: i + 1) {
          out += mapLatex(String(chars[(i + 1)..<close]))
          i = close + 1
          continue
        }
      }
      out.append(chars[i])
      i += 1
    }
    return out
  }

  private static func closingIndex(_ chars: [Character], open: Int, delimiter: Character) -> Int? {
    var j = open
    while j + 1 < chars.count {
      if chars[j] == delimiter, chars[j + 1] == delimiter { return j }
      j += 1
    }
    return nil
  }

  private static func inlineClosingIndex(_ chars: [Character], open: Int) -> Int? {
    guard open < chars.count, !chars[open].isWhitespace else { return nil }
    var j = open
    while j < chars.count {
      if chars[j] == "\\" {
        j += 2
        continue
      }
      if chars[j] == "$" {
        let content = chars[open..<j]
        guard !content.isEmpty,
          !chars[j - 1].isWhitespace,
          !content.contains(where: { $0.isNewline }),
          content.count < 200
        else { return nil }
        let after = j + 1
        if after < chars.count, chars[after].isNumber { return nil }
        return j
      }
      j += 1
    }
    return nil
  }

  private static func mapLatex(_ latex: String) -> String {
    var s = latex
    s = replace(s, #"\\frac\s*\{([^{}]*)\}\s*\{([^{}]*)\}"#, "$1/$2")
    s = replace(s, #"\\sqrt\s*\{([^{}]*)\}"#, "√$1")
    s = replace(
      s, #"\\(?:text|textrm|mathrm|mathbf|mathit|mathsf|mathcal|operatorname)\s*\{([^{}]*)\}"#, "$1"
    )
    s = replaceCommands(s)
    s = replace(s, #"\\([%&#_${}])"#, "$1")
    s = replaceScripts(s, marker: "^", table: superscripts)
    s = replaceScripts(s, marker: "_", table: subscripts)
    for (from, to) in [
      ("\\,", " "), ("\\;", " "), ("\\:", " "), ("\\!", ""), ("\\ ", " "), ("\\quad", "  "),
      ("\\qquad", "    "),
    ] {
      s = s.replacingOccurrences(of: from, with: to)
    }
    s = s.replacingOccurrences(of: "{", with: "").replacingOccurrences(of: "}", with: "")
    return s.trimmingCharacters(in: .whitespaces)
  }

  private static func replaceCommands(_ s: String) -> String {
    guard let regex = try? NSRegularExpression(pattern: #"\\([a-zA-Z]+)"#) else { return s }
    let ns = s as NSString
    var result = ""
    var last = 0
    for m in regex.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
      result += ns.substring(with: NSRange(location: last, length: m.range.location - last))
      let name = ns.substring(with: m.range(at: 1))
      result += symbols[name] ?? name
      last = m.range.location + m.range.length
    }
    result += ns.substring(from: last)
    return result
  }

  private static func replaceScripts(_ s: String, marker: Character, table: [Character: Character])
    -> String
  {
    guard let regex = try? NSRegularExpression(pattern: "\\\(marker)(\\{[^{}]*\\}|.)") else {
      return s
    }
    let ns = s as NSString
    var result = ""
    var last = 0
    for m in regex.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
      result += ns.substring(with: NSRange(location: last, length: m.range.location - last))
      var group = ns.substring(with: m.range(at: 1))
      group = group.replacingOccurrences(of: "{", with: "").replacingOccurrences(of: "}", with: "")
      let mapped = group.map { table[$0].map(String.init) ?? nil }
      if mapped.allSatisfy({ $0 != nil }), !group.isEmpty {
        result += mapped.compactMap { $0 }.joined()
      } else {
        result += "\(marker)\(group)"
      }
      last = m.range.location + m.range.length
    }
    result += ns.substring(from: last)
    return result
  }

  private static func replace(_ s: String, _ pattern: String, _ template: String) -> String {
    guard let regex = try? NSRegularExpression(pattern: pattern) else { return s }
    let range = NSRange(location: 0, length: (s as NSString).length)
    return regex.stringByReplacingMatches(in: s, range: range, withTemplate: template)
  }

  private static let superscripts: [Character: Character] = [
    "0": "⁰", "1": "¹", "2": "²", "3": "³", "4": "⁴", "5": "⁵", "6": "⁶",
    "7": "⁷", "8": "⁸", "9": "⁹", "+": "⁺", "-": "⁻", "=": "⁼", "(": "⁽",
    ")": "⁾", "n": "ⁿ", "i": "ⁱ",
  ]
  private static let subscripts: [Character: Character] = [
    "0": "₀", "1": "₁", "2": "₂", "3": "₃", "4": "₄", "5": "₅", "6": "₆",
    "7": "₇", "8": "₈", "9": "₉", "+": "₊", "-": "₋", "=": "₌", "(": "₍",
    ")": "₎", "a": "ₐ", "e": "ₑ", "i": "ᵢ", "j": "ⱼ", "n": "ₙ", "x": "ₓ",
  ]

  private static let symbols: [String: String] = [
    "rightarrow": "→", "to": "→", "gets": "←", "leftarrow": "←",
    "leftrightarrow": "↔", "Rightarrow": "⇒", "Leftarrow": "⇐",
    "Leftrightarrow": "⇔", "implies": "⇒", "iff": "⇔", "uparrow": "↑",
    "downarrow": "↓", "mapsto": "↦", "longrightarrow": "⟶", "longleftarrow": "⟵",
    "leq": "≤", "le": "≤", "geq": "≥", "ge": "≥", "neq": "≠", "ne": "≠",
    "approx": "≈", "equiv": "≡", "sim": "∼", "simeq": "≃", "cong": "≅",
    "propto": "∝", "ll": "≪", "gg": "≫", "subset": "⊂", "supset": "⊃",
    "subseteq": "⊆", "supseteq": "⊇", "in": "∈", "notin": "∉", "ni": "∋",
    "times": "×", "div": "÷", "pm": "±", "mp": "∓", "cdot": "·", "ast": "∗",
    "star": "⋆", "circ": "∘", "bullet": "•", "oplus": "⊕", "otimes": "⊗",
    "cup": "∪", "cap": "∩", "wedge": "∧", "vee": "∨", "neg": "¬", "lnot": "¬",
    "setminus": "∖",
    "sum": "∑", "prod": "∏", "int": "∫", "oint": "∮", "partial": "∂",
    "nabla": "∇", "infty": "∞", "sqrt": "√", "forall": "∀", "exists": "∃",
    "nexists": "∄", "emptyset": "∅", "varnothing": "∅",
    "alpha": "α", "beta": "β", "gamma": "γ", "delta": "δ", "epsilon": "ε",
    "varepsilon": "ε", "zeta": "ζ", "eta": "η", "theta": "θ", "vartheta": "ϑ",
    "iota": "ι", "kappa": "κ", "lambda": "λ", "mu": "μ", "nu": "ν", "xi": "ξ",
    "pi": "π", "rho": "ρ", "sigma": "σ", "tau": "τ", "upsilon": "υ", "phi": "φ",
    "varphi": "φ", "chi": "χ", "psi": "ψ", "omega": "ω",
    "Gamma": "Γ", "Delta": "Δ", "Theta": "Θ", "Lambda": "Λ", "Xi": "Ξ",
    "Pi": "Π", "Sigma": "Σ", "Phi": "Φ", "Psi": "Ψ", "Omega": "Ω",
    "ldots": "…", "dots": "…", "cdots": "⋯", "vdots": "⋮", "ddots": "⋱",
    "prime": "′", "angle": "∠", "perp": "⊥", "parallel": "∥", "degree": "°",
    "deg": "°", "hbar": "ℏ", "ell": "ℓ", "Re": "ℜ", "Im": "ℑ", "aleph": "ℵ",
    "top": "⊤", "bot": "⊥", "therefore": "∴", "because": "∵", "checkmark": "✓",
  ]
}
