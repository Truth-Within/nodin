> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# AI configuration
ai.chat uses a configured OpenAI-compatible chat-completions endpoint. It requires an explicitly granted network origin and model identifier. Optional credential is a vault reference ID, which also requires a credential capability grant.

For a locally running compatible provider, a typical URL is http://127.0.0.1:11434/v1/chat/completions. The user must install a model and start that provider independently. nodin does not supply model weights or paid access.

The adapter sends the prompt and returns the JSON response. It has not been verified against a live model in this environment. Tool calling, autonomous agent permissions, memory, RAG, embeddings, natural-language workflow generation and provider-specific Anthropic/Gemini protocols are not implemented. Untrusted model text is data; no node automatically executes generated commands.
