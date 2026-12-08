public enum MoveOffer {
  public static func shows(
    answeredByCloud: Bool, servers: [ServerKind], dismissed: Bool
  ) -> Bool {
    answeredByCloud && !dismissed && !servers.contains { !$0.isCloud }
  }
}
