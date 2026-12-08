pub const TOKENS: &str = r#"
:root {
  color-scheme: light;

  --bg: #fbf7f0;
  --surface: #f1efea;
  --fg: #1a1b1e;
  --fg-2: #5f5d59;
  --accent: #17726b;
  --seal: #1a1b1e;
  --seal-text: #fbf7f0;
  --hairline: #e0ddd6;
  --hairline-emphasis: #8a8782;

  --accent-text: #fbf7f0;
  --work: #a94f28;

  /* Status is brand, never the platform's own green and red. */
  --status-ok: #17726b;
  --status-fail: #b3261e;

  /* Collateral voice only: the wordmark and display headlines. It must not
     reach buttons, nav links or labels, which are --ui and --mono. The app
     is stricter still and confines the serif to the wordmark alone. */
  --display: "Fraunces", ui-serif, Georgia, serif;
  --ui: "Inter", -apple-system, BlinkMacSystemFont, "Helvetica Neue", Arial, sans-serif;
  --mono: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}

@media (prefers-color-scheme: dark) {
  :root {
    color-scheme: dark;

    --bg: #1a1b1e;
    --surface: #232428;
    --fg: #fbf7f0;
    --fg-2: #a5a39e;
    --accent: #4fb3a8;
    --seal: #fbf7f0;
    --seal-text: #1a1b1e;
    --hairline: #303136;
    --hairline-emphasis: #76746f;
    --accent-text: #1a1b1e;
    --work: #de7a47;
    --status-ok: #4fb3a8;
    --status-fail: #f08a7e;
  }
}
"#;
