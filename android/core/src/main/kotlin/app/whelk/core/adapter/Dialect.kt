package app.whelk.core.adapter

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
enum class Dialect(
    val wire: String,
) {
    @SerialName("lm_studio")
    LM_STUDIO("lm_studio"),

    @SerialName("ollama")
    OLLAMA("ollama"),

    @SerialName("mlx_lm")
    MLX_LM("mlx_lm"),

    @SerialName("vllm")
    VLLM("vllm"),

    @SerialName("open_webui")
    OPEN_WEBUI("open_webui"),

    @SerialName("unsloth")
    UNSLOTH("unsloth"),

    @SerialName("llama_cpp")
    LLAMA_CPP("llama_cpp"),

    @SerialName("generic")
    GENERIC("generic"),
    ;

    val defaultPort: Int?
        get() =
            when (this) {
                LM_STUDIO -> 1234
                OLLAMA -> 11434
                MLX_LM -> 8081
                LLAMA_CPP -> 8080
                VLLM -> 8000
                OPEN_WEBUI -> 3000
                UNSLOTH -> null
                GENERIC -> null
            }

    val identityPath: String?
        get() = if (this == LLAMA_CPP) "props" else null

    val displayName: String
        get() =
            when (this) {
                LM_STUDIO -> "LM Studio"
                OLLAMA -> "Ollama"
                MLX_LM -> "mlx-lm"
                VLLM -> "vLLM"
                OPEN_WEBUI -> "Open WebUI"
                UNSLOTH -> "Unsloth"
                LLAMA_CPP -> "llama.cpp"
                GENERIC -> "OpenAI-compatible"
            }

    companion object {
        fun fromWire(value: String): Dialect = entries.firstOrNull { it.wire == value } ?: GENERIC
    }
}
