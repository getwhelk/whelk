import Foundation
import Testing

@testable import Whelk

@Suite struct MathTokenizerTests {

  @Test func inlineCommandMapsToUnicode() {
    #expect(MathTokenizer.render("The arrows ($\\rightarrow$)") == "The arrows (→)")
    #expect(MathTokenizer.render("Slow $\\rightarrow$ Fast") == "Slow → Fast")
  }

  @Test func greekAndOperators() {
    #expect(MathTokenizer.render("$\\alpha \\times \\beta$") == "α × β")
    #expect(MathTokenizer.render("$\\pi \\approx 3.14$") == "π ≈ 3.14")
    #expect(MathTokenizer.render("$x \\leq y \\geq z$") == "x ≤ y ≥ z")
  }

  @Test func blockMath() {
    #expect(MathTokenizer.render("$$\\Sigma = \\sum x_i$$") == "Σ = ∑ xᵢ")
  }

  @Test func superAndSubscripts() {
    #expect(MathTokenizer.render("$x^2$") == "x²")
    #expect(MathTokenizer.render("$x^{10}$") == "x¹⁰")
    #expect(MathTokenizer.render("$a_i$") == "aᵢ")
    #expect(MathTokenizer.render("$x^z$") == "x^z")
  }

  @Test func fracSqrtAndText() {
    #expect(MathTokenizer.render("$\\frac{a}{b}$") == "a/b")
    #expect(MathTokenizer.render("$\\sqrt{2}$") == "√2")
    #expect(MathTokenizer.render("$\\text{done}$") == "done")
  }

  @Test func unknownCommandDegradesToWord() {
    #expect(MathTokenizer.render("$\\foobar$") == "foobar")
  }

  @Test func currencyIsLeftAlone() {
    for prose in [
      "It costs $5 and $10 total.",
      "I paid $5.",
      "Between $5-$10.",
      "$100",
      "$ 5 $",
    ] {
      #expect(MathTokenizer.render(prose) == prose, "\(prose) must be left literal")
    }
  }

  @Test func escapedDollarIsLiteral() {
    #expect(MathTokenizer.render("Price: \\$5") == "Price: $5")
  }

  @Test func escapedPunctuationInsideMath() {
    #expect(MathTokenizer.render("$50\\%$") == "50%")
    #expect(MathTokenizer.render("$a \\& b$") == "a & b")
    #expect(MathTokenizer.render("$x \\# y$") == "x # y")
  }

  @Test func plainTextUntouched() {
    #expect(MathTokenizer.render("no math here") == "no math here")
    #expect(MathTokenizer.render("unterminated $x") == "unterminated $x")
  }

}
