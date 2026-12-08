import Foundation

public enum Dialect: String, Codable, Sendable, CaseIterable {
  case lmStudio = "lm_studio"
  case ollama
  case mlxLM = "mlx_lm"
  case vllm
  case openWebUI = "open_webui"
  case unsloth
  case llamaCpp = "llama_cpp"
  case generic

  public var defaultPort: Int? {
    switch self {
    case .lmStudio: 1234
    case .ollama: 11434
    case .mlxLM: 8081
    case .vllm: 8000
    case .unsloth: nil
    case .openWebUI: 3000
    case .llamaCpp: 8080
    case .generic: nil
    }
  }

  public var apiPathPrefix: String {
    switch self {
    case .openWebUI: "api"
    case .lmStudio, .ollama, .mlxLM, .vllm, .unsloth, .llamaCpp, .generic: "v1"
    }
  }

  public var discoveryPorts: [Int] {
    switch self {
    case .mlxLM: [8081, 8080]
    default: defaultPort.map { [$0] } ?? []
    }
  }

  public var identityPath: String? {
    switch self {
    case .llamaCpp: "props"
    case .lmStudio, .ollama, .mlxLM, .vllm, .openWebUI, .unsloth, .generic: nil
    }
  }

  public var displayName: String {
    switch self {
    case .lmStudio: "LM Studio"
    case .ollama: "Ollama"
    case .mlxLM: "mlx-lm"
    case .vllm: "vLLM"
    case .openWebUI: "Open WebUI"
    case .unsloth: "Unsloth"
    case .llamaCpp: "llama.cpp"
    case .generic: "OpenAI-compatible"
    }
  }
}
