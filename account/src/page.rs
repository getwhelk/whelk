use crate::fonts::FONT_FACE_CSS;
use crate::text::escape_html;
use crate::tokens::TOKENS;

const STYLE_RULES: &str = r#"  * { box-sizing: border-box; }
  body {
    margin: 0;
    background: var(--bg);
    color: var(--fg);
    font: 16px/1.55 var(--ui);
    padding: 48px 20px;
  }
  main { max-width: 34rem; margin: 0 auto; }
  .label {
    font-family: var(--mono);
    font-size: 0.72rem;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--fg-2);
    margin: 0 0 2px;
  }
  h1 {
    font-family: var(--display);
    font-weight: 300;
    font-size: 2rem;
    line-height: 1.1;
    margin: 0 0 12px;
  }
  p { margin: 0 0 14px; }
  a { color: var(--accent); }
  .code {
    font-family: var(--mono);
    font-size: 1.25rem;
    letter-spacing: 0.08em;
    background: var(--surface);
    border: 1px solid var(--hairline);
    padding: 14px 16px;
    margin: 0 0 18px;
    overflow-wrap: anywhere;
    user-select: all;
  }
  form { margin: 0 0 18px; }
  fieldset { border: 0; padding: 0; margin: 0 0 16px; }
  legend, label.field {
    display: block;
    font-weight: 600;
    margin: 0 0 6px;
  }
  label.choice { display: block; margin: 0 0 6px; }
  input[type="number"] {
    font: inherit;
    color: var(--fg);
    background: var(--surface);
    border: 1px solid var(--hairline-emphasis);
    border-radius: 0;
    padding: 10px 12px;
    width: 9rem;
    margin: 0 0 16px;
  }
  input[type="radio"] { accent-color: var(--accent); }
  button {
    font: 600 0.95rem/1 var(--ui);
    padding: 14px 22px;
    background: var(--accent);
    color: var(--accent-text);
    border: 1px solid var(--accent);
    border-radius: 0;
    cursor: pointer;
  }
  button:hover { background: transparent; color: var(--accent); }
  button:focus-visible, input:focus-visible, a:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 3px;
  }
"#;

const ACCOUNT_BODY: &str = r#"  <p class="label">Whelk</p>
  <h1>Enterprise seats</h1>
  <p>
    $25 per seat per month, or $250 per seat per year. No seat minimum, no
    volume tiers, no trial. Seats are the only thing Whelk charges for.
  </p>
  <p>
    A seat buys the Enterprise module for the Whelk Server you run: org
    policy, an audit log with export, and admin pages for your license, your
    roster and your audit trail. It includes the commercial license for the
    apps and support.
  </p>
  <p>
    Whelk is free for personal use. Every app and Whelk Server run in full,
    with no account and no limit on use. Sync stays free.
  </p>
  <p>
    This address sells seats, and it issues and renews licenses. It holds no
    conversation and no part of your record.
  </p>
  <p>
    <a href="https://getwhelk.com/docs/enterprise">Read how to install
    Enterprise</a>, or write to
    <a href="mailto:sales@getwhelk.com">sales@getwhelk.com</a> with a question.
  </p>"#;

const BUY_BODY: &str = r#"  <p class="label">Whelk</p>
  <h1>Buy Enterprise seats</h1>
  <p>
    Whelk is free for personal use. Every app and Whelk Server run in full,
    with no account and no limit on use.
  </p>
  <p>
    This address issues and renews licenses. It holds no conversation and no
    part of your record.
  </p>
  <p>
    Commercial use of the apps needs a commercial license, which comes with
    Enterprise: governance and support for organizations, as a separately
    licensed module.
  </p>
  <p>
    Enterprise costs $25 per seat per month, or $250 per seat per year. You
    pay for the seat count and nothing else. There is no minimum, no trial and
    no metered use.
  </p>
  <form method="post" action="/checkout">
    <label class="field" for="seats">Seats</label>
    <input id="seats" name="seats" type="number" min="1" step="1" value="1" inputmode="numeric" required>
    <fieldset>
      <legend>Billing</legend>
      <label class="choice"><input type="radio" name="term" value="month" checked> Monthly, $25 per seat</label>
      <label class="choice"><input type="radio" name="term" value="year"> Yearly, $250 per seat</label>
    </fieldset>
    <button type="submit">Continue to payment</button>
  </form>
  <p>
    Stripe takes the payment for Grazier Ventures LLC. After payment, this
    address shows your setup code once, and your license arrives by email.
  </p>
  <p>
    <a href="https://getwhelk.com">Read about Whelk</a>, or write to
    <a href="mailto:sales@getwhelk.com">sales@getwhelk.com</a> about Enterprise.
  </p>"#;

const ORDER_REFUSED_BODY: &str = r#"  <p class="label">Whelk Enterprise</p>
  <h1>Check the order</h1>
  <p>
    The order needs a seat count of 1 or more and a monthly or yearly term.
    Nothing was charged.
  </p>
  <p><a href="/">Go back to the order</a> and try again.</p>"#;

const CHECKOUT_FAILED_BODY: &str = r#"  <p class="label">Whelk Enterprise</p>
  <h1>Payment did not start</h1>
  <p>
    Stripe did not open a payment page, so nothing was charged.
  </p>
  <p>
    <a href="/">Go back to the order</a> and try again in a minute. If it
    fails again, write to
    <a href="mailto:sales@getwhelk.com">sales@getwhelk.com</a>.
  </p>"#;

const SETUP_BEFORE: &str = r#"  <p class="label">Whelk Server setup</p>
  <h1>Your setup code</h1>
  <p class="code">"#;

const SETUP_AFTER: &str = r#"</p>
  <p>
    Keep this code. It is shown once, on this page, and it is gone when you
    leave or reload.
  </p>
  <p>
    The license email carries your sealed organization key. This code opens
    it. Your Whelk Server asks for the code when you paste the key into its
    Enterprise admin page, at /enterprise/admin/key.
  </p>
  <p>
    The account no longer holds the code. Write it down, or keep it with the
    license email.
  </p>"#;

const GONE_BODY: &str = r#"  <p class="label">Whelk Server setup</p>
  <h1>This setup code is gone</h1>
  <p>
    A setup code is shown once, and only for an hour after payment. This one
    was already shown, or the hour has passed.
  </p>
  <p>
    If you paid a moment ago, the code may not be ready yet. Reload this page
    in a minute.
  </p>
  <p>
    Otherwise write to
    <a href="mailto:support@getwhelk.com">support@getwhelk.com</a> and say when you paid.
  </p>"#;

const SHELL_HEAD: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>"#;

const SHELL_STYLE: &str = r#"</title>
<meta name="robots" content="noindex">
<style>"#;

const SHELL_BODY: &str = r#"</style>
</head>
<body>
<main>
"#;

const SHELL_END: &str = r#"
</main>
</body>
</html>"#;

fn shell(title: &str, body: &str) -> String {
    let style = format!("{FONT_FACE_CSS}\n{TOKENS}\n{STYLE_RULES}");
    [
        SHELL_HEAD,
        title,
        SHELL_STYLE,
        &style,
        SHELL_BODY,
        body,
        SHELL_END,
    ]
    .concat()
}

pub fn account_page() -> String {
    shell("Whelk account", ACCOUNT_BODY)
}

pub fn buy_page() -> String {
    shell("Whelk account", BUY_BODY)
}

pub fn order_refused_page() -> String {
    shell("Whelk Enterprise order", ORDER_REFUSED_BODY)
}

pub fn checkout_failed_page() -> String {
    shell("Whelk Enterprise order", CHECKOUT_FAILED_BODY)
}

pub fn setup_code_page(code: &str) -> String {
    shell(
        "Whelk setup code",
        &format!("{SETUP_BEFORE}{}{SETUP_AFTER}", escape_html(code)),
    )
}

pub fn setup_code_gone_page() -> String {
    shell("Whelk setup code", GONE_BODY)
}
