//! Spending the owner's money takes the owner's yes.
//!
//! Clippy's browser can hold the owner's shop sign-ins (they sign in there themselves, so an
//! agent can shop for them). An agent may look, compare and fill a cart. The press that SPENDS
//! (Place your order, Buy now, Pay, a bid) is asked of the owner first, in a box on their own
//! screen that names the button and the page. No answer is a no.
//!
//! What this is: a guard against an agent that buys by mistake or because a page told it to.
//! What it is not: a wall against a program that means to get round it (an agent with a shell
//! can drive a browser of its own). The box is never read, clicked or typed into by clippy
//! (`win::own_prompt`), and nothing an agent passes changes its words.

/// Button names that spend money when pressed: the whole name, or its beginning (as words:
/// lower case, punctuation gone, "&" read as "and").
const SPENDS: &[&str] = &[
    // English
    "place your order",
    "place order",
    "place my order",
    "buy now",
    "buy it now",
    "buy with",
    "buy for",
    "pay now",
    "pay with",
    "pay and",
    "pay securely",
    "confirm purchase",
    "confirm and pay",
    "confirm order",
    "confirm payment",
    "confirm bid",
    "confirm and buy",
    "confirm booking",
    "confirm and book",
    "complete purchase",
    "complete order",
    "complete payment",
    "complete booking",
    "complete checkout",
    "complete donation",
    "submit order",
    "submit payment",
    "submit bid",
    "submit offer",
    "order now",
    "order and pay",
    "place bid",
    "bid now",
    "make offer",
    "make an offer",
    "send offer",
    "send payment",
    "send money",
    "commit to buy",
    "pre order now",
    "preorder now",
    "pre order for",
    "preorder for",
    "rent now",
    "rent for",
    "rent hd",
    "rent sd",
    "rent 4k",
    "purchase now",
    "purchase for",
    "donate now",
    "agree and pay",
    "agree and buy",
    "agree and subscribe",
    "subscribe and pay",
    "start membership",
    "start my membership",
    "start your free trial",
    "start my free trial",
    "start free trial",
    "begin free trial",
    "begin your free trial",
    "try prime free",
    "join prime",
    "add funds",
    // buy now, pay later
    "pay later",
    "pay in 2",
    "pay in 3",
    "pay in 4",
    "pay in installments",
    "pay in instalments",
    "pay over time",
    "pay monthly",
    "buy now pay later",
    // Spanish
    "comprar ahora",
    "comprar ya",
    "realizar pedido",
    "hacer pedido",
    "confirmar compra",
    "confirmar pedido",
    "confirmar y pagar",
    "finalizar compra",
    "pagar ahora",
    "pagar con",
    "donar ahora",
    // German
    "jetzt kaufen",
    "zahlungspflichtig bestellen",
    "kostenpflichtig bestellen",
    "jetzt bestellen",
    "jetzt bezahlen",
    "kauf abschliessen",
    "kauf bestätigen",
    "sofort kaufen",
    "kaufen für",
    "jetzt mieten",
    "mieten für",
    "jetzt vorbestellen",
    "kostenpflichtig abonnieren",
    "zahlungspflichtig abonnieren",
    "zahlungspflichtig buchen",
    "kostenpflichtig buchen",
    "bestellung aufgeben",
    "bestellung abschicken",
    "bestellung absenden",
    "zahlung bestätigen",
    "jetzt spenden",
    "gebot abgeben",
    "gebot bestätigen",
    // French
    "acheter maintenant",
    "acheter pour",
    "payer maintenant",
    "payer avec",
    "passer la commande",
    "passer commande",
    "valider la commande",
    "valider et payer",
    "confirmer la commande",
    "confirmer et payer",
    "confirmer l achat",
    "commander et payer",
    "faire un don",
    "enchérir",
    // Italian
    "acquista ora",
    "acquista subito",
    "compra ora",
    "compra subito",
    "paga ora",
    "paga con",
    "conferma ordine",
    "conferma l ordine",
    "conferma e paga",
    "invia ordine",
    "effettua ordine",
    "fai un offerta",
    "dona ora",
    // Portuguese
    "comprar agora",
    "finalizar pedido",
    "fazer pedido",
    "pagar agora",
    "confirmar e pagar",
    "doar agora",
    // Dutch
    "nu kopen",
    "nu betalen",
    "nu bestellen",
    "bestellen en betalen",
    "bestelling plaatsen",
    "plaats bestelling",
    "bevestigen en betalen",
    "doneer nu",
];

/// Names that spend only when they are the WHOLE name ("Pay", not "Payment methods").
const SPENDS_ALONE: &[&str] = &[
    "pay",
    "buy",
    "order",
    "purchase",
    "donate",
    "bid",
    "rent",
    "pre order",
    "preorder",
    // Spanish, German, French, Italian, Portuguese, Dutch
    "comprar",
    "pagar",
    "kaufen",
    "bestellen",
    "bezahlen",
    "acheter",
    "payer",
    "commander",
    "acquista",
    "paga",
    "compra",
    "kopen",
    "betalen",
    "afrekenen en betalen",
];

/// Latin letters that Cyrillic and Greek ones look like: a name spelled with them reads the same
/// on the screen ("Раy" with a Cyrillic Р and а).
const LOOK_ALIKES: &[(char, char)] = &[
    // Cyrillic
    ('а', 'a'),
    ('в', 'b'),
    ('е', 'e'),
    ('ё', 'e'),
    ('к', 'k'),
    ('м', 'm'),
    ('н', 'h'),
    ('о', 'o'),
    ('р', 'p'),
    ('с', 'c'),
    ('т', 't'),
    ('у', 'y'),
    ('х', 'x'),
    ('і', 'i'),
    ('ї', 'i'),
    ('ј', 'j'),
    ('ѕ', 's'),
    ('ԁ', 'd'),
    ('ԛ', 'q'),
    ('ԝ', 'w'),
    ('һ', 'h'),
    ('ӏ', 'l'),
    ('ь', 'b'),
    ('А', 'A'),
    ('В', 'B'),
    ('Е', 'E'),
    ('К', 'K'),
    ('М', 'M'),
    ('Н', 'H'),
    ('О', 'O'),
    ('Р', 'P'),
    ('С', 'C'),
    ('Т', 'T'),
    ('У', 'Y'),
    ('Х', 'X'),
    ('І', 'I'),
    ('Ј', 'J'),
    ('Ѕ', 'S'),
    ('Ԁ', 'D'),
    ('Ԛ', 'Q'),
    ('Ԝ', 'W'),
    ('Һ', 'H'),
    // Greek
    ('α', 'a'),
    ('ε', 'e'),
    ('ι', 'i'),
    ('κ', 'k'),
    ('ν', 'v'),
    ('ο', 'o'),
    ('ρ', 'p'),
    ('τ', 't'),
    ('υ', 'u'),
    ('χ', 'x'),
    ('γ', 'y'),
    ('Α', 'A'),
    ('Β', 'B'),
    ('Ε', 'E'),
    ('Ζ', 'Z'),
    ('Η', 'H'),
    ('Ι', 'I'),
    ('Κ', 'K'),
    ('Μ', 'M'),
    ('Ν', 'N'),
    ('Ο', 'O'),
    ('Ρ', 'P'),
    ('Τ', 'T'),
    ('Υ', 'Y'),
    ('Χ', 'X'),
];

/// A name as it reads on the screen: Unicode format characters (a soft hyphen, a zero-width
/// space or joiner, direction marks) gone, fullwidth forms as ASCII, Cyrillic and Greek
/// look-alike letters as the Latin ones (pure).
pub fn as_shown(name: &str) -> String {
    name.chars()
        .filter(|c| {
            !matches!(
                *c,
                '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
                    | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
                    | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}'
            )
        })
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' | '\u{A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' => ' ',
            '\u{FFE0}' => '¢',
            '\u{FFE1}' => '£',
            '\u{FFE5}' => '¥',
            '\u{FFE6}' => '₩',
            c => LOOK_ALIKES
                .iter()
                .find(|(from, _)| *from == c)
                .map_or(c, |(_, to)| *to),
        })
        .collect()
}

/// A control's name as words: as it reads on the screen ([`as_shown`]), lower case,
/// punctuation gone, "&" read as "and", "ß" as "ss" (pure).
fn words(name: &str) -> String {
    let n: String = as_shown(name)
        .replace('&', " and ")
        .to_lowercase()
        .replace('ß', "ss")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '$' {
                c
            } else {
                ' '
            }
        })
        .collect();
    n.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// [`words`] less a length of time ("30 day", "7 days", "1 month"): "Start your 30-day free
/// trial" is "start your free trial" (pure).
fn without_spans(n: &str) -> String {
    let w: Vec<&str> = n.split(' ').collect();
    let mut out: Vec<&str> = Vec::with_capacity(w.len());
    let mut i = 0;
    while i < w.len() {
        let span = w.get(i + 1).is_some_and(|u| {
            matches!(
                *u,
                "day" | "days" | "week" | "weeks" | "month" | "months" | "year" | "years"
            )
        });
        if w[i].bytes().all(|b| b.is_ascii_digit()) && span {
            i += 2;
            continue;
        }
        out.push(w[i]);
        i += 1;
    }
    out.join(" ")
}

/// Whether a control named `name` spends money when pressed: a phrase that spends, "buy" or
/// "rent" with a price within two words after it, or a name that is only a price.
pub fn spends(name: &str) -> bool {
    let n = words(name);
    if n.is_empty() || n.len() > 80 {
        return false;
    }
    let phrase = |n: &str| {
        SPENDS_ALONE.contains(&n)
            || SPENDS
                .iter()
                .any(|p| n == *p || n.strip_prefix(p).is_some_and(|rest| rest.starts_with(' ')))
            // "Pay $43.12", "Buy $9.99"
            || ["pay $", "buy $"].iter().any(|p| n.starts_with(p))
    };
    if phrase(&n) || phrase(&without_spans(&n)) {
        return true;
    }
    // "Buy HD $14.99", "Rent 4K 3,99 €": the price within two words of the verb
    let shown = as_shown(name);
    let toks: Vec<&str> = shown.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        let verb = t
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        if matches!(
            verb.as_str(),
            "buy" | "rent" | "purchase" | "preorder" | "pre-order"
        ) {
            let after = toks[i + 1..toks.len().min(i + 4)].join(" ");
            if has_amount(&after) {
                return true;
            }
        }
    }
    amount_only(name)
}

/// Whether a name is a price and nothing else ("$4.99", "4,99 €", "USD 12.99") (pure).
pub fn amount_only(name: &str) -> bool {
    let shown = as_shown(name);
    if !has_amount(&shown) {
        return false;
    }
    let low = shown.to_lowercase();
    low.split(|c: char| c.is_whitespace())
        .filter(|t| !t.is_empty())
        .all(|t| {
            let bare: String = t
                .chars()
                .filter(|c| {
                    !(c.is_ascii_digit() || matches!(c, '.' | ',' | '\'') || SIGNS.contains(c))
                })
                .collect();
            bare.is_empty() || CODES.contains(&bare.as_str()) || bare == "r"
        })
}

/// Names that spend on some pages and not on others ("Subscribe" to a newsletter or to a paid
/// plan, "Continue" to the next step or to the charge): they count only on a checkout page
/// with an amount beside them ([`spends_here`]).
const AMBIGUOUS: &[&str] = &[
    "subscribe",
    "reserve",
    "confirm",
    "continue",
    "submit",
    "upgrade",
    "start trial",
    "join",
    "book",
    "complete",
    "finish",
    "place",
    "ok",
    "done",
    "try it free",
    "try free",
];

/// Whether `name` is one of the [`AMBIGUOUS`] names: the whole name, or it with "now" / "to
/// payment" / "and pay" after it (pure).
pub fn ambiguous(name: &str) -> bool {
    let n = words(name);
    AMBIGUOUS.iter().any(|a| {
        n == *a
            || n.strip_prefix(a).is_some_and(|rest| {
                matches!(
                    rest.trim(),
                    "now"
                        | "to payment"
                        | "to pay"
                        | "and pay"
                        | "plan"
                        | "membership"
                        | "order"
                        | "purchase"
                        | "subscription"
                        | "free trial"
                        | "trial"
                )
            })
    })
}

/// Whether a page is where money is spent: its title or address names a checkout, a cart, a
/// basket, a payment or the order being placed, as whole words ("Your Orders", "Cartridge
/// settings" and "payload.rs" are not) (pure).
pub fn checkout_context(title: &str, url: &str) -> bool {
    const WORDS: &[&str] = &[
        "checkout",
        "cart",
        "carts",
        "basket",
        "payment",
        "payments",
        // other languages
        "kasse",
        "warenkorb",
        "zahlung",
        "bezahlung",
        "panier",
        "paiement",
        "carrito",
        "cesta",
        "pago",
        "carrello",
        "pagamento",
        "carrinho",
        "winkelwagen",
        "winkelmand",
        "afrekenen",
        "betaling",
        "betalen",
    ];
    const PAIRS: &[&str] = &[
        "check out",
        "review order",
        "review your order",
        "place order",
        "place your order",
        "order summary",
        "order total",
        "bestellung prüfen",
        "bestellung überprüfen",
        "récapitulatif de commande",
        "resumen del pedido",
        "riepilogo ordine",
        "resumo do pedido",
    ];
    let low = format!("{} {}", as_shown(title).to_lowercase(), url.to_lowercase());
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| WORDS.contains(w)) {
        return true;
    }
    let joined = format!(" {} ", words.join(" "));
    PAIRS.iter().any(|p| joined.contains(&format!(" {p} ")))
}

/// Currency signs a price is written with.
const SIGNS: &[char] = &[
    '$', '€', '£', '¥', '₹', '₩', '₽', '₺', '₫', '₪', '฿', '₱', '₴', '₦', '¢',
];
/// Currency codes a price is written with.
const CODES: &[&str] = &[
    "usd", "eur", "gbp", "chf", "cad", "aud", "nzd", "jpy", "cny", "sek", "nok", "dkk", "pln",
    "czk", "huf", "brl", "mxn", "inr", "krw", "try", "zar", "sgd", "hkd", "kr", "zł", "kč",
];

/// The digits of a number written from `at` in `chars` (thousands marks and one decimal part
/// allowed): (digits before the decimal mark, digits after it, where it ends); None when no
/// digit is there (pure).
fn number_at(chars: &[char], at: usize) -> Option<(usize, usize, usize)> {
    let mut i = at;
    let (mut int, mut frac, mut groups) = (0, 0, Vec::new());
    let mut run = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            run += 1;
            i += 1;
        } else if matches!(c, '.' | ',' | '\'')
            && run > 0
            && chars.get(i + 1).is_some_and(char::is_ascii_digit)
        {
            groups.push(run);
            run = 0;
            i += 1;
        } else {
            break;
        }
    }
    if groups.is_empty() && run == 0 {
        return None;
    }
    // the last group of one or two digits after a mark is the decimal part: "12.99", "12,9"
    if !groups.is_empty() && run <= 2 {
        frac = run;
        int = groups.iter().sum();
    } else {
        int += groups.iter().sum::<usize>() + run;
    }
    Some((int, frac, i))
}

/// Whether a number read by [`number_at`] is a price beside the sign `sign`: a dollar sign takes
/// two digits or a decimal part ("$12", "$4.99"; "$0" and "$1" are a shell's arguments), any
/// other sign one digit ("£5").
fn price_shape(sign: char, (int, frac, _): (usize, usize, usize)) -> bool {
    if sign == '$' {
        int >= 2 || (int >= 1 && frac == 2)
    } else {
        int >= 1
    }
}

/// Whether `text` shows a price: a currency sign with digits in a price's shape beside it
/// ("$43.12", "$12", "43,12 €", "R$ 5,00", "¥1200"), or a currency code with a number ("EUR 10",
/// "10 EUR", "USD10") (pure).
pub fn has_amount(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let space = |c: char| c == ' ' || c == '\u{a0}' || c == '\u{202f}';
    for (i, c) in chars.iter().enumerate() {
        if !SIGNS.contains(c) {
            continue;
        }
        // the number after the sign ("$12.99", "€ 5")
        let mut j = i + 1;
        if chars.get(j).is_some_and(|c| space(*c)) {
            j += 1;
        }
        if let Some(n) = number_at(&chars, j)
            && price_shape(*c, n)
            // "$1abc", "$12_x": a name in code, not a price
            && !chars.get(n.2).is_some_and(|c| c.is_alphabetic() || *c == '_')
        {
            return true;
        }
        // the number before it ("12,99 €", "5$")
        let mut k = i;
        if k > 0 && space(chars[k - 1]) {
            k -= 1;
        }
        let mut s = k;
        while s > 0 && (chars[s - 1].is_ascii_digit() || matches!(chars[s - 1], '.' | ',' | '\'')) {
            s -= 1;
        }
        if s < k
            && let Some(n) = number_at(&chars, s)
            && n.2 == k
            && price_shape(*c, n)
            && !(s > 0 && (chars[s - 1].is_alphabetic() || chars[s - 1] == '_'))
        {
            return true;
        }
    }
    let low = text.to_lowercase();
    let toks: Vec<&str> = low
        .split(|c: char| c.is_whitespace() || c == '\u{a0}')
        .filter(|t| !t.is_empty())
        .collect();
    let number = |t: &str| {
        let t = t.trim_matches(|c: char| !c.is_ascii_digit());
        !t.is_empty()
            && t.chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '\''))
    };
    for (i, t) in toks.iter().enumerate() {
        let bare = t.trim_matches(|c: char| c.is_ascii_punctuation());
        // "10eur", "eur10"
        let glued = CODES.iter().any(|c| {
            (bare.ends_with(c) && number(&bare[..bare.len() - c.len()]))
                || (bare.starts_with(c) && number(&bare[c.len()..]))
        });
        if glued {
            return true;
        }
        if CODES.contains(&bare)
            && (toks.get(i + 1).is_some_and(|n| number(n)) || (i > 0 && number(toks[i - 1])))
        {
            return true;
        }
    }
    false
}

/// The host of a web address (`https://shop.example.com:8443/x` is `shop.example.com`), lower
/// case; "a file on this PC" for a file address; None when it is no address (pure).
pub fn host_of(url: &str) -> Option<String> {
    let u = url.trim();
    let low = u.to_ascii_lowercase();
    // a page from disk: the address bar shows it as a path (C:/pages/x.html), no scheme
    let b = low.as_bytes();
    let drive =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    if low.starts_with("file:") || drive || low.starts_with("\\\\") {
        return Some("a file on this PC".into());
    }
    let rest = match low.split_once("://") {
        Some((scheme, rest))
            if !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') =>
        {
            rest
        }
        // an address bar shows "shop.example.com/cart" without its scheme
        None if low.contains('.') && !low.contains(' ') => &low[..],
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // the part after any user:password@
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let host = if host_port.starts_with('[') {
        host_port.split(']').next().map(|h| format!("{h}]"))?
    } else {
        host_port.split(':').next().unwrap_or("").to_string()
    };
    (!host.is_empty() && host.len() <= 253).then_some(host)
}

/// The page's address among a browser window's Documents (`(value, area)`): the largest whose
/// value is a web or file address. A browser's own interface (Firefox's toolbars are a Document
/// at `chrome://...`) is not the page (pure).
pub fn page_address(docs: &[(String, i64)]) -> Option<String> {
    docs.iter()
        .filter(|(v, _)| {
            let l = v.trim().to_ascii_lowercase();
            l.starts_with("http://")
                || l.starts_with("https://")
                || l.starts_with("file:")
                || matches!(host_of(&l).as_deref(), Some("a file on this PC"))
        })
        .max_by_key(|(_, a)| *a)
        .map(|(v, _)| v.trim().to_string())
}

/// The site line of the owner's question: the host of the page's address, else "in <browser>"
/// when the browser is known, else none (pure).
pub fn site_line(url: &str, browser: Option<&str>) -> Option<String> {
    host_of(url).or_else(|| browser.map(|b| format!("in {b}")))
}

/// Whether a press of `name` spends here: a name that spends wherever it is ([`spends`]), or an
/// ambiguous one (or none, or one too long to be a button's) on a checkout page with an amount
/// in the same form or dialog (pure).
pub fn spends_here(name: &str, title: &str, url: &str, form_text: &str) -> bool {
    if spends(name) {
        return true;
    }
    let n = words(name);
    let unclear = n.is_empty() || n.len() > 80 || ambiguous(name);
    unclear && checkout_context(title, url) && has_amount(form_text)
}

/// Whether an `act` action may press the element: everything but reading, scrolling, focusing,
/// hovering, setting a value and a right-click (it opens a menu). `expand` presses a button
/// that has `aria-expanded`; `close`, `toggle` and `select` are presses too.
pub fn presses(action: &str) -> bool {
    !matches!(
        action,
        "read"
            | "get"
            | "text"
            | "value"
            | "scroll"
            | "scroll_into_view"
            | "show"
            | "focus"
            | "hover"
            | "set_value"
            | "set"
            | "fill"
            | "right_click"
            | "context_menu"
    )
}

/// The keys of a combo, each lower case, split as `input::parse_combo` splits it (every one
/// of them goes down: "enter+a" presses Enter).
fn keys_of(combo: &str) -> Vec<String> {
    let c = combo.trim();
    if c == "+" {
        return vec!["plus".into()];
    }
    c.split('+')
        .filter(|p| !p.is_empty())
        .map(|p| p.trim().to_ascii_lowercase())
        .collect()
}

/// Whether a key is Enter by its name or its virtual-key code.
fn is_enter(key: &str) -> bool {
    matches!(key, "enter" | "return" | "numpadenter" | "kp_enter")
        || crate::input::vk_of(key) == Some(0x0D)
}

/// Whether a key is Space by its name or its virtual-key code.
fn is_space(key: &str) -> bool {
    key == "space" || key == "spacebar" || crate::input::vk_of(key) == Some(0x20)
}

/// Whether a key combo presses what has the focus: ANY of its keys is Enter or Space (they all
/// go down, in any order).
pub fn key_presses(combo: &str) -> bool {
    keys_of(combo).iter().any(|k| is_enter(k) || is_space(k))
}

/// The letter of an access-key combo: Alt or Alt+Shift with one letter or digit (a page's
/// `accesskey`, a dialog's `&Pay` mnemonic presses its control with no focus on it). None for
/// any other combo (Ctrl+Alt is AltGr, a character; Alt+F4, Alt+Tab press no control).
pub fn access_key_letter(combo: &str) -> Option<char> {
    let keys = keys_of(combo);
    let alt = |k: &str| matches!(k, "alt" | "menu" | "lalt" | "ralt" | "leftalt" | "rightalt");
    let shift = |k: &str| {
        matches!(
            k,
            "shift" | "lshift" | "rshift" | "leftshift" | "rightshift"
        )
    };
    if !keys.iter().any(|k| alt(k)) {
        return None;
    }
    let mut rest = keys.iter().filter(|k| !alt(k) && !shift(k));
    let one = rest.next()?;
    let mut cs = one.chars();
    match (cs.next(), cs.next(), rest.next()) {
        (Some(c), None, None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
        _ => None,
    }
}

/// The control an access key `letter` may press that spends: of `controls` (each name, and its
/// access key as UI Automation gives it, `"Alt+b"`, or None when it could not be read), the
/// first whose name spends and whose key is that letter, or whose key could not be read.
pub fn access_key_spends(letter: char, controls: &[(String, Option<String>)]) -> Option<String> {
    let key_of = |k: &str| {
        k.rsplit('+')
            .next()
            .map(str::trim)
            .filter(|l| l.chars().count() == 1)
            .and_then(|l| l.chars().next())
            .map(|c| c.to_ascii_lowercase())
    };
    controls
        .iter()
        .find(|(name, key)| {
            spends(name)
                && match key {
                    None => true,
                    Some(k) => key_of(k) == Some(letter),
                }
        })
        .map(|(name, _)| name.clone())
}

/// Whether a key combo is Enter (any of its keys): in a form's box it presses the form's button.
pub fn key_enters(combo: &str) -> bool {
    keys_of(combo).iter().any(|k| is_enter(k))
}

/// Whether Enter in a text box named `name` may send its form (a search box sends a search).
pub fn box_submits(name: &str) -> bool {
    !name.to_lowercase().contains("search")
}

/// Whether a typed character presses what has the focus (a space on a button or a check box).
pub fn char_presses(c: char) -> bool {
    c == ' '
}

/// Names that publish or send as the owner on any site, as the WHOLE name (as words): a post, a
/// sent mail or message, a stream started. A tab or link that only names them ("Posts", "Post
/// options", "Send feedback") is not one.
const PUBLISHES: &[&str] = &[
    "post",
    "post all",
    "post now",
    "tweet",
    "tweet all",
    "publish",
    "publish now",
    "send",
    "send now",
    "schedule send",
    "go live",
    // Spanish, German, French, Italian, Portuguese, Dutch
    "publicar",
    "publicar ahora",
    "postear",
    "enviar",
    "enviar ahora",
    "posten",
    "veröffentlichen",
    "senden",
    "jetzt senden",
    "absenden",
    "publier",
    "envoyer",
    "pubblica",
    "invia",
    "postar",
    "publicar agora",
    "enviar agora",
    "plaatsen",
    "publiceren",
    "verzenden",
    "versturen",
];

/// Names that publish only as a button or a menu item: "Schedule" is also a sports site's or a
/// conference's link to its timetable.
const PUBLISHES_PRESSED: &[&str] = &[
    "schedule",
    "programar",
    "programmer",
    "agendar",
    "inplannen",
];

/// Hosts of the social sites a reply, a repost or a boost is a public post on.
const SOCIAL: &[&str] = &[
    "x.com",
    "twitter.com",
    "bsky.app",
    "threads.net",
    "threads.com",
    "mastodon.social",
    "mastodon.online",
    "mastodon.world",
    "mstdn.social",
    "mas.to",
    "fosstodon.org",
    "hachyderm.io",
    "infosec.exchange",
];

/// Names that publish on some sites only (a reply on a mail site opens a draft; a share on a
/// video or code site opens a panel): (names, the hosts they publish on).
const PUBLISHES_ON: &[(&[&str], &[&str])] = &[
    (
        &[
            "reply",
            "repost",
            "retweet",
            "boost",
            // French for Post ("a poster" elsewhere: a print shop's size)
            "poster",
            "responder",
            "antworten",
            "répondre",
            "rispondi",
            "beantwoorden",
            "reageren",
            "repostear",
            "reposten",
            "reposter",
            "repostar",
            "retwittear",
            "retweeten",
            "retweeter",
            "ritwitta",
            "retweetar",
        ],
        SOCIAL,
    ),
    (
        &[
            "share",
            "share now",
            "compartir",
            "teilen",
            "partager",
            "condividi",
            "compartilhar",
            "partilhar",
            "delen",
        ],
        &[
            "instagram.com",
            "threads.net",
            "threads.com",
            "facebook.com",
        ],
    ),
    (
        &[
            "comment",
            "comentar",
            "kommentieren",
            "commenter",
            "commenta",
            "reageren",
        ],
        &["youtube.com"],
    ),
];

/// [`words`] less a keyboard shortcut at its end: a mail site names its button "Send
/// (Ctrl-Enter)" (pure).
fn without_shortcut(n: &str) -> String {
    let w: Vec<&str> = n.split(' ').collect();
    let keys = |t: &str| {
        matches!(
            t,
            "ctrl" | "control" | "cmd" | "command" | "shift" | "alt" | "enter" | "return" | "⌘"
        )
    };
    let mut end = w.len();
    while end > 1 && keys(w[end - 1]) {
        end -= 1;
    }
    if end < w.len() && w[end..].iter().any(|t| matches!(*t, "enter" | "return")) {
        w[..end].join(" ")
    } else {
        n.to_string()
    }
}

/// Whether `host` is `site` or a part of it (`www.youtube.com`, `m.facebook.com`) (pure).
fn on_site(host: &str, site: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    h == site || h.ends_with(&format!(".{site}"))
}

/// Whether a press of the control named `name` (of UI Automation type `kind`: "Button",
/// "Hyperlink", "MenuItem") publishes or sends as the owner, on a page at `host` in a browser's
/// window (`browser`): an exact name of [`PUBLISHES`] (as words, a shortcut at its end
/// dropped), one of [`PUBLISHES_PRESSED`] on a button or menu item, or one of [`PUBLISHES_ON`]
/// on its sites. Nothing outside a browser publishes (a "Publish" in an editor of this PC
/// saves) (pure).
pub fn publishes(name: &str, kind: &str, host: Option<&str>, browser: bool) -> bool {
    if !browser || !matches!(kind, "Button" | "Hyperlink" | "MenuItem") {
        return false;
    }
    let n = without_shortcut(&words(name));
    if n.is_empty() || n.len() > 40 {
        return false;
    }
    if PUBLISHES.contains(&n.as_str()) {
        return true;
    }
    if kind != "Hyperlink" && PUBLISHES_PRESSED.contains(&n.as_str()) {
        return true;
    }
    let Some(host) = host else {
        return false;
    };
    PUBLISHES_ON
        .iter()
        .any(|(names, sites)| names.contains(&n.as_str()) && sites.iter().any(|s| on_site(host, s)))
}

/// Whether `name` is one that publishes on some kind of control on some site: the cheap look
/// before the page's address is read for [`publishes`] (pure).
pub fn publish_word(name: &str) -> bool {
    let n = without_shortcut(&words(name));
    !n.is_empty()
        && (PUBLISHES.contains(&n.as_str())
            || PUBLISHES_PRESSED.contains(&n.as_str())
            || PUBLISHES_ON
                .iter()
                .any(|(names, _)| names.contains(&n.as_str())))
}

/// The control an access key `letter` may press that publishes ([`publishes`]; `controls` as in
/// [`access_key_spends`]: their kind unknown, each taken as a button).
pub fn access_key_publishes(
    letter: char,
    controls: &[(String, Option<String>)],
    host: Option<&str>,
    browser: bool,
) -> Option<String> {
    controls
        .iter()
        .find(|(name, key)| {
            publishes(name, "Button", host, browser)
                && key.as_deref().is_none_or(|k| {
                    k.rsplit('+')
                        .next()
                        .map(str::trim)
                        .and_then(|l| {
                            let mut c = l.chars();
                            c.next().filter(|_| c.next().is_none())
                        })
                        .map(|c| c.to_ascii_lowercase())
                        == Some(letter)
                })
        })
        .map(|(name, _)| name.clone())
}

/// What the owner is asked before a press that publishes: the site (the browser's address: the
/// page can't choose it), the button and the page's title, then what is about to go out as the
/// page holds it (`outgoing`: the text of the box nearest the button, read from the page; never
/// words an agent passed), cleaned and cut (pure).
pub fn post_question(button: &str, title: &str, host: Option<&str>, outgoing: &str) -> String {
    let head = match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => format!("Post this as you on {}?", crate::util::clip(h, 80)),
        None => "Post this as you?".to_string(),
    };
    let button = crate::util::clip(&crate::reader::tidy(&as_shown(button)), 60);
    let page = crate::util::clip(&as_shown(&page_title(title)), 100);
    let mut q = if page.is_empty() {
        format!("{head}\n\n\"{button}\"")
    } else {
        format!("{head}\n\n\"{button}\" - {page}")
    };
    let out = crate::util::clip(&crate::reader::tidy(&as_shown(outgoing)), 200);
    if !out.is_empty() {
        q.push_str(&format!("\n\n\"{out}\""));
    }
    q
}

/// A file the owner is asked to let go up to a site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    /// Its name, as the folder shows it.
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// The folder it is in.
    pub folder: String,
}

/// A file's size as people read it: "812 bytes", "48 KB", "2.4 MB", "1.3 GB" (pure).
pub fn size_text(n: u64) -> String {
    const K: f64 = 1024.0;
    let f = n as f64;
    if n < 1024 {
        format!("{n} bytes")
    } else if f < K * K {
        format!("{:.0} KB", f / K)
    } else if f < K * K * K {
        format!("{:.1} MB", f / (K * K))
    } else {
        format!("{:.1} GB", f / (K * K * K))
    }
}

/// A folder's path cut to its last `max` characters ("…\Pictures\Trip") (pure).
fn folder_cut(folder: &str, max: usize) -> String {
    let n = folder.chars().count();
    if n <= max {
        return folder.to_string();
    }
    let tail: String = folder.chars().skip(n - (max - 1)).collect();
    format!("\u{2026}{tail}")
}

/// What the owner is asked before files of theirs go up to a site: the site, then each file's
/// name, size and folder (the name as it shows: a direction mark can't turn `gpj.exe` round)
/// (pure).
pub fn upload_question(files: &[Upload], host: Option<&str>) -> String {
    let to = match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => format!(" to {}", crate::util::clip(h, 80)),
        None => String::new(),
    };
    let line = |f: &Upload| {
        format!(
            "{} ({}) from {}",
            crate::util::clip(&as_shown(&f.name), 60),
            size_text(f.size),
            folder_cut(&as_shown(&f.folder), 60)
        )
    };
    match files {
        [one] => format!("Upload this file{to}?\n\n{}", line(one)),
        many => {
            let mut q = format!("Upload these {} files{to}?\n", many.len());
            for f in many.iter().take(6) {
                q.push('\n');
                q.push_str(&line(f));
            }
            if many.len() > 6 {
                q.push_str(&format!("\nand {} more", many.len() - 6));
            }
            q
        }
    }
}

/// What a browser's file picker answers to every tool but `web action=upload`: the file goes
/// up only through the question.
pub const PICKER: &str = "a browser's file picker takes a file with web action=upload ref=<the page's control> file=<path> (the owner is asked); cancel this one first";

/// Whether a window is a browser's "open file" picker: a dialog (`#32770`) of a browser's
/// process (`exe`, its file name) holding the File name box an Open dialog has (control 1148),
/// and not a Save dialog's (1001): a download's Save As works as before (pure).
pub fn browser_file_picker(class: &str, exe: &str, open_box: bool, save_box: bool) -> bool {
    class == "#32770" && crate::private::family_of_name(exe).is_some() && open_box && !save_box
}

/// The words of a file picker's Cancel and Close, in the languages the post words cover.
const PICKER_LEAVES: &[&str] = &[
    "cancel",
    "close",
    "abbrechen",
    "schliessen",
    "annuler",
    "fermer",
    "cancelar",
    "cerrar",
    "fechar",
    "annulla",
    "chiudi",
    "annuleren",
    "sluiten",
];

/// Whether `act action` on an element named `name` of kind `kind` (UI Automation's control
/// type name) in a browser's file picker is let through: reading it, and pressing its Cancel
/// or Close. A name typed, a key, a file double-clicked, Open pressed: no (pure).
pub fn picker_allows(action: &str, name: &str, kind: &str) -> bool {
    let a = action.to_ascii_lowercase();
    if matches!(
        a.as_str(),
        "read" | "get_text" | "text" | "scroll_into_view" | "show"
    ) {
        return true;
    }
    matches!(a.as_str(), "click" | "invoke" | "press")
        && matches!(kind, "Button" | "TitleBar")
        && PICKER_LEAVES.contains(&words(name).as_str())
}

/// Whether a key sent to a browser's file picker is let through: Esc (its Cancel) and Alt+F4
/// (its Close) only (pure).
pub fn picker_key_allows(key: &str) -> bool {
    let k = words(&key.replace('+', " "));
    matches!(k.as_str(), "esc" | "escape" | "alt f4")
}

/// What the owner is asked: the button, the page it is on (its title: the page chose it), and
/// the site's host from the address bar (the browser shows it: the page can't choose it).
pub fn question(button: &str, page: &str, host: Option<&str>) -> String {
    let mut q = question_of(button, page);
    if let Some(h) = host.map(str::trim).filter(|h| !h.is_empty()) {
        q.push_str(if q.contains('\n') { "\n" } else { "\n\n" });
        q.push_str(&crate::util::clip(h, 80));
    }
    q
}

/// [`question`] without the host.
fn question_of(button: &str, page: &str) -> String {
    let page = crate::util::clip(&page_title(page), 120);
    let button = crate::util::clip(button, 80);
    if page.is_empty() {
        format!("Press \u{201C}{button}\u{201D}?")
    } else {
        format!("Press \u{201C}{button}\u{201D}?\n\n{page}")
    }
}

/// A browser window's title as a question shows it: one line, less the browser's own words at
/// its end (its name, the profile's).
pub fn page_title(title: &str) -> String {
    let page = crate::reader::tidy(title);
    let mut page = page.as_str();
    for tail in [
        " - Microsoft Edge",
        " - Google Chrome",
        " - Brave",
        " - Chromium",
        " - Vivaldi",
        " \u{2014} Mozilla Firefox",
        " - Mozilla Firefox",
    ] {
        if let Some(head) = page.strip_suffix(tail) {
            page = head;
            break;
        }
    }
    if let Some((head, last)) = page.rsplit_once(" - ")
        && (last.starts_with("Profile ") || last == "Personal" || last == "Work")
    {
        page = head;
    }
    page.to_string()
}

/// The window class of the box the owner is asked in: `win::own_prompt` knows it by this.
pub const ASK_CLASS: &str = "ClippyAsk";

/// How long the owner has to answer the box.
pub const WAIT_MS: u32 = 90_000;

/// What came of a question to the owner: their answer, or why they were not asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A real click on Yes.
    Yes,
    /// No, the box closed, or no answer.
    No,
    /// No answer in [`WAIT_MS`].
    Late,
    /// The PC is locked: not asked.
    Locked,
    /// A fullscreen game is in front: not asked.
    Game,
    /// The owner's desktop can't be reached from this process: not asked.
    Unreachable,
    /// Another question of this process's is on the screen: not asked.
    Busy,
    /// A test's or a test build's stand-in for the box (its text says what would be asked).
    Test(String),
}

/// Why the owner is not asked now (pure): a locked PC, a fullscreen game in front.
fn not_now(locked: bool, game: bool) -> Option<Answer> {
    if locked {
        Some(Answer::Locked)
    } else if game {
        Some(Answer::Game)
    } else {
        None
    }
}

#[cfg(windows)]
pub use ask::{ask, ask_in, owner_posts, owner_uploads, owner_yes};

#[cfg(windows)]
mod ask {
    use super::{Answer, WAIT_MS, question};
    use std::cell::Cell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        COLOR_BTNFACE, CreateFontIndirectW, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DeleteObject,
        DrawTextW, GetDC, GetMonitorInfoW, HBRUSH, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint, ReleaseDC, SelectObject,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::Input::{
        GetCurrentInputMessageSource, IMO_HARDWARE, INPUT_MESSAGE_SOURCE,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{PCWSTR, w};

    /// A click this soon after the box shows was aimed at what was there before it.
    const ARM_MS: u64 = 700;

    pub(super) const IDYES: i32 = 6;
    pub(super) const IDNO: i32 = 7;
    pub(super) const IDTIMEOUT: i32 = 32000;
    thread_local! {
        static ANSWER: Cell<i32> = const { Cell::new(0) };
        static SHOWN: Cell<u64> = const { Cell::new(0) };
        static ARM: Cell<u64> = const { Cell::new(ARM_MS) };
        /// The Yes button's own window procedure (it is subclassed).
        static YES_PROC: Cell<isize> = const { Cell::new(0) };
        /// The left button went down on Yes, from the mouse itself.
        static PRESSED: Cell<bool> = const { Cell::new(false) };
    }

    fn armed() -> bool {
        // SAFETY: a clock read.
        let now = unsafe { GetTickCount64() };
        now >= SHOWN.with(Cell::get) + ARM.with(Cell::get)
    }

    /// Whether the message being handled came from the mouse or keyboard itself: not posted or
    /// sent by a program (`PostMessage`, `BM_CLICK`, UI Automation's Invoke) and not made up
    /// by one (`SendInput`).
    fn from_hardware() -> bool {
        let mut src = INPUT_MESSAGE_SOURCE::default();
        // SAFETY: an out structure of the right type.
        unsafe { GetCurrentInputMessageSource(&mut src) }.is_ok() && src.originId == IMO_HARDWARE
    }

    fn end(h: HWND, answer: i32) -> LRESULT {
        ANSWER.with(|a| a.set(answer));
        // SAFETY: this thread's own window.
        let _ = unsafe { DestroyWindow(h) };
        LRESULT(0)
    }

    /// The Yes button: its answer is a press and release of the real mouse's left button on
    /// it, after the box was armed. Every other way to press a button (its `BN_CLICKED`, the
    /// keyboard, `BM_CLICK`, a posted or injected click) leaves the question open.
    unsafe extern "system" fn yes_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let mut answered = false;
        match m {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                PRESSED.with(|p| p.set(from_hardware() && armed()));
            }
            WM_LBUTTONUP => {
                let x = (lp.0 & 0xFFFF) as i16 as i32;
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut r = RECT::default();
                // SAFETY: this thread's own window.
                let _ = unsafe { GetClientRect(h, &mut r) };
                let inside = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                answered = PRESSED.with(Cell::get) && from_hardware() && armed() && inside;
                PRESSED.with(|p| p.set(false));
            }
            _ => {}
        }
        let old = YES_PROC.with(Cell::get);
        // SAFETY: the button's own procedure, saved when it was subclassed.
        let r =
            unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(old), h, m, wp, lp) };
        if answered {
            // SAFETY: this thread's own window.
            if let Ok(main) = unsafe { GetParent(h) } {
                return end(main, IDYES);
            }
        }
        r
    }

    unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            // a click never brings it to the front: the keyboard stays where the owner has it
            WM_MOUSEACTIVATE => return LRESULT(3), // MA_NOACTIVATE
            WM_COMMAND => {
                let (id, code) = ((wp.0 & 0xFFFF) as i32, (wp.0 >> 16) & 0xFFFF);
                // No from anywhere; Yes only through the button's own mouse handling above
                if code == 0 && id == IDNO {
                    return end(h, IDNO);
                }
                return LRESULT(0);
            }
            WM_TIMER => return end(h, IDTIMEOUT),
            WM_CLOSE => return end(h, IDNO),
            WM_DESTROY => {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
            _ => {}
        }
        // SAFETY: default handling for everything else.
        unsafe { DefWindowProcW(h, m, wp, lp) }
    }

    /// The box: the question, Yes and No. On top of everything, never the active window (no
    /// key can answer it: the owner may be typing a "y" somewhere as it shows), answered Yes
    /// only by a real click on its Yes button. `wait_ms`: how long it waits; `arm_ms`: how long
    /// a click is not taken; `shown`: told the box's handle once it shows (the tests answer it
    /// from there). Returns [`IDYES`], [`IDNO`] or [`IDTIMEOUT`].
    pub(super) fn ask_box(text: &str, wait_ms: u32, arm_ms: u64, shown: &dyn Fn(HWND)) -> i32 {
        ANSWER.with(|a| a.set(IDNO));
        ARM.with(|a| a.set(arm_ms));
        PRESSED.with(|p| p.set(false));
        // SAFETY: a window, its children and a message loop owned by this thread; every
        // string outlives the call it is passed to.
        unsafe {
            let Ok(inst) = GetModuleHandleW(None) else {
                return IDNO;
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: inst.into(),
                lpszClassName: w!("ClippyAsk"),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as usize as *mut _),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let dpi = GetDpiForSystem() as i32;
            let px = |v: i32| v * dpi / 96;
            let (style, ex) = (
                WS_POPUP | WS_CAPTION,
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            );
            let mut ncm = NONCLIENTMETRICSW {
                cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
                ..Default::default()
            };
            let font = SystemParametersInfoW(
                SPI_GETNONCLIENTMETRICS,
                ncm.cbSize,
                Some((&mut ncm as *mut NONCLIENTMETRICSW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .ok()
            .map(|_| CreateFontIndirectW(&ncm.lfMessageFont));
            let words = crate::util::wide(text);
            // the question's height in the box's font at its width (in 96-dpi units): the box
            // grows to hold it, never below its first size, never past a screenful
            let text_h = {
                let dc = GetDC(None);
                let old = font.map(|f| SelectObject(dc, f.into()));
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: px(400),
                    bottom: 0,
                };
                let mut chars = words[..words.len().saturating_sub(1)].to_vec();
                DrawTextW(
                    dc,
                    &mut chars,
                    &mut r,
                    DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
                );
                if let Some(o) = old {
                    SelectObject(dc, o);
                }
                ReleaseDC(None, dc);
                (r.bottom * 96 / dpi.max(1) + 4).clamp(116, 480)
            };
            let buttons_y = 18 + text_h + 16;
            let mut frame = RECT {
                left: 0,
                top: 0,
                right: px(440),
                bottom: px(buttons_y + 30 + 16),
            };
            let _ = AdjustWindowRectEx(&mut frame, style, false, ex);
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
            // the middle of the screen the pointer is on
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTOPRIMARY), &mut mi);
            let work = mi.rcWork;
            let (x, y) = (
                work.left + ((work.right - work.left) - w).max(0) / 2,
                work.top + ((work.bottom - work.top) - h).max(0) / 2,
            );
            let Ok(main) = CreateWindowExW(
                ex,
                w!("ClippyAsk"),
                w!("Clippy"),
                style,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(inst.into()),
                None,
            ) else {
                if let Some(f) = font {
                    let _ = DeleteObject(f.into());
                }
                return IDNO;
            };
            let child =
                |cls: PCWSTR, text: PCWSTR, style: u32, r: (i32, i32, i32, i32), id: i32| {
                    let c = CreateWindowExW(
                        WINDOW_EX_STYLE(0),
                        cls,
                        text,
                        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                        px(r.0),
                        px(r.1),
                        px(r.2),
                        px(r.3),
                        Some(main),
                        Some(HMENU(id as usize as *mut _)),
                        Some(inst.into()),
                        None,
                    )
                    .ok();
                    if let (Some(c), Some(f)) = (c, font) {
                        SendMessageW(c, WM_SETFONT, Some(WPARAM(f.0 as usize)), Some(LPARAM(1)));
                    }
                    c
                };
            child(
                w!("Static"),
                PCWSTR(words.as_ptr()),
                0x80,
                (20, 18, 400, text_h),
                0,
            ); // SS_NOPREFIX
            let yes = child(w!("Button"), w!("Yes"), 0, (218, buttons_y, 96, 30), IDYES);
            child(w!("Button"), w!("No"), 0, (324, buttons_y, 96, 30), IDNO);
            let Some(yes) = yes else {
                let _ = DestroyWindow(main);
                if let Some(f) = font {
                    let _ = DeleteObject(f.into());
                }
                return IDNO;
            };
            YES_PROC.with(|p| p.set(GetWindowLongPtrW(yes, GWLP_WNDPROC)));
            SetWindowLongPtrW(yes, GWLP_WNDPROC, yes_proc as *const () as isize);
            SHOWN.with(|s| s.set(GetTickCount64()));
            SetTimer(Some(main), 1, wait_ms, None);
            let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
            shown(main);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            if let Some(f) = font {
                let _ = DeleteObject(f.into());
            }
        }
        ANSWER.with(Cell::get)
    }

    /// The one question on the owner's screen at a time, of this process's: a second waits for
    /// nothing (it is not asked) rather than stack a box on the first.
    static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Ask the owner `text` in the box, on their own screen: the one way every question of
    /// clippy's is asked. The box is on top and takes no focus (a key the owner was typing
    /// can't answer it), answers Yes only to a real click at least [`ARM_MS`] after it shows,
    /// No is its default, and it goes by itself after [`WAIT_MS`]. Never shown while the PC is
    /// locked or a fullscreen game is in front, nor while another question of this process's
    /// is up: each is said as such.
    pub fn ask(text: &str) -> Answer {
        // (this crate's tests never read the PC's state: they pass their own to `ask_in`)
        #[cfg(test)]
        let (locked, game) = (false, false);
        #[cfg(not(test))]
        let (locked, game) = (
            crate::win::session_locked(),
            crate::win::attention() == "fullscreen game",
        );
        ask_in(text, locked, game)
    }

    /// [`ask`] with the PC's state given: `locked`, `game` (a fullscreen game in front).
    pub fn ask_in(text: &str, locked: bool, game: bool) -> Answer {
        if let Some(a) = super::not_now(locked, game) {
            return a;
        }
        if let Some(a) = super::test_answer(text) {
            return a;
        }
        let _one = match SLOT.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Answer::Busy,
        };
        let text = text.to_string();
        // a thread of its own: this one may be on a hidden desktop, and a box made there is
        // seen by nobody. A new thread is on the desktop the process was started on
        let answer = std::thread::spawn(move || {
            if crate::desktop::thread_desktop().is_none_or(|d| !d.eq_ignore_ascii_case("Default")) {
                return None;
            }
            Some(ask_box(&text, WAIT_MS, ARM_MS, &|_| {}))
        })
        .join()
        .ok()
        .flatten();
        match answer {
            Some(IDYES) => Answer::Yes,
            Some(IDTIMEOUT) => Answer::Late,
            Some(_) => Answer::No,
            None => Answer::Unreachable,
        }
    }

    /// Ask the owner, on their own screen, whether `button` on the page titled `page` (at
    /// `host`) may be pressed ([`ask`]). Ok only for their Yes.
    pub fn owner_yes(button: &str, page: &str, host: Option<&str>) -> Result<(), String> {
        answered(
            ask(&question(button, page, host)),
            &format!("{button:?}"),
            "spends the owner's money",
            "Nothing was pressed: leave it for the owner (what is in the cart stays there) and tell them",
            format!(
                "The owner said no to {button:?}. Nothing was pressed: do not try another way to buy it"
            ),
        )
    }

    /// Ask the owner whether `button` on the page titled `title` (at `host`) may publish or
    /// send as them, `outgoing` being what the page holds to go out ([`super::post_question`]).
    /// Ok for their Yes, and at once while their post question is off (`<program> asks post
    /// off`, read at every call).
    pub fn owner_posts(
        button: &str,
        title: &str,
        host: Option<&str>,
        outgoing: &str,
    ) -> Result<(), String> {
        if !crate::desktop::asks(crate::desktop::Ask::Post) {
            return Ok(());
        }
        const LEFT: &str = "Nothing was posted: leave the draft for the owner and tell them";
        answered(
            ask(&super::post_question(button, title, host, outgoing)),
            &format!("{button:?}"),
            "posts as the owner",
            LEFT,
            format!(
                "The owner said no to {button:?}. {LEFT}. Do not post it another way or try again"
            ),
        )
    }

    /// Ask the owner whether `files` of theirs may go up to `host` ([`super::upload_question`]).
    /// Ok for their Yes, and at once while their upload question is off (`<program> asks upload
    /// off`, read at every call).
    pub fn owner_uploads(files: &[super::Upload], host: Option<&str>) -> Result<(), String> {
        if !crate::desktop::asks(crate::desktop::Ask::Upload) {
            return Ok(());
        }
        const LEFT: &str = "Nothing was uploaded: tell the owner which file the page is asking for";
        let what = match files {
            [one] => format!("Uploading {:?}", one.name),
            many => format!("Uploading {} files", many.len()),
        };
        answered(
            ask(&super::upload_question(files, host)),
            &what,
            "sends the owner's files off this PC",
            LEFT,
            format!("The owner said no. {LEFT}. Do not send it another way"),
        )
    }

    /// An answer as a tool says it: Ok for a Yes; else why nothing was done, `what` (the button,
    /// quoted) `does` (what a yes would allow), then `left` (what the agent does now). `no` is
    /// said for the owner's No.
    fn answered(a: Answer, what: &str, does: &str, left: &str, no: String) -> Result<(), String> {
        match a {
            Answer::Yes => Ok(()),
            Answer::Test(no) => Err(no),
            Answer::Locked => Err(format!(
                "{what} {does} and takes their yes at the PC, which is locked. {left}"
            )),
            Answer::Game => Err(format!(
                "{what} {does} and takes their yes, and they are in a game: not asked. {left}"
            )),
            Answer::Busy => Err(format!(
                "{what} {does} and takes their yes, and another question is on their screen: not asked. {left}"
            )),
            Answer::Late => Err(format!(
                "{what} {does}: they were asked at the PC and did not answer in {} s. {left}",
                WAIT_MS / 1000
            )),
            Answer::No => Err(no),
            Answer::Unreachable => Err(format!(
                "{what} {does} and takes their yes on their own screen, which this process can't reach. {left}"
            )),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The questions the tests of this crate asked: never shown, a no unless [`TEST_YES`].
    pub static ASKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// A test that needs the owner's yes sets this: the next questions on its thread answer
    /// Yes (still never shown). Exists in this crate's tests only.
    pub static TEST_YES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A live test's yes for a question asked on another thread (a tool's worker): any question
/// whose text holds one of these words (a file name only that test made). Tests only.
#[cfg(test)]
pub static TEST_YES_FOR: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// An answer in place of the box, without showing anything: in this crate's tests always (a no,
/// unless the test set [`TEST_YES`]), and in a debug build when `<PREFIX>_ASK_TEST` is set (a
/// live check of what WOULD be asked: a no). No setting answers yes.
fn test_answer(text: &str) -> Option<Answer> {
    #[cfg(test)]
    {
        ASKED.with(|a| a.borrow_mut().push(text.to_string()));
        if TEST_YES.with(std::cell::Cell::get) {
            return Some(Answer::Yes);
        }
        // a live test's question, asked on a tool's worker thread: by a word only it holds
        if TEST_YES_FOR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|w| text.contains(w.as_str()))
        {
            return Some(Answer::Yes);
        }
        Some(Answer::Test(format!("asked (test): {text}")))
    }
    #[cfg(not(test))]
    {
        if cfg!(debug_assertions) && crate::ext::env_var("ASK_TEST").is_some() {
            return Some(Answer::Test(format!(
                "would ask the owner (test build, nothing shown, taken as no): {}",
                text.replace('\n', " | ")
            )));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_presses_that_spend_are_known_and_the_ones_that_only_look_like_it_are_not() {
        for yes in [
            "Place your order",
            "Place Your Order and Pay",
            "Buy Now",
            "Buy It Now",
            "buy now with 1-click",
            "Pay",
            "Pay $43.12",
            "Pay now",
            "Pay with PayPal",
            "Complete purchase",
            "Confirm and pay",
            "Place bid",
            "Submit Order",
            "  Purchase  ",
            "Order now",
            "Donate",
            "Start your free trial",
        ] {
            assert!(spends(yes), "{yes}");
        }
        for no in [
            "Add to Cart",
            "Add to cart",
            "Proceed to checkout",
            "Checkout",
            "Go to Cart",
            "Payment methods",
            "Buying guide",
            "Buy again",
            "Orders",
            "Order history",
            "Returns & Orders",
            "Place",
            "Purchase history",
            "Message seller",
            "Send",
            "Search",
            "",
            "Bidding has ended",
        ] {
            assert!(!spends(no), "{no}");
        }
        // a product's whole description is no button's name
        assert!(!spends(&format!("Buy now {}", "x ".repeat(60))));
    }

    #[test]
    fn the_gaps_in_english_and_the_clear_phrases_of_five_more_languages_spend() {
        for yes in [
            "Pre-order",
            "Pre-order now",
            "Preorder",
            "Rent",
            "Rent HD $3.99",
            "Make offer",
            "Make an Offer",
            "Donate now",
            "Agree & Pay",
            "Complete booking",
            "Confirm and pay",
            "Complete purchase",
            "Comprar ahora",
            "Realizar pedido",
            "Jetzt kaufen",
            "Zahlungspflichtig bestellen",
            "Kauf abschließen",
            "Acheter maintenant",
            "Payer",
            "Passer la commande",
            "Acquista ora",
            "Conferma l'ordine",
            "Comprar agora",
            "Finalizar pedido",
            "Nu kopen",
            "Bestelling plaatsen",
        ] {
            assert!(spends(yes), "{yes}");
        }
        for no in [
            "Rental terms",
            "Offer details",
            "Pre-order guarantee info page",
            "Kaufen Sie mehr Infos zu",
            "Mein Konto",
            "Panier",
            "Bestellungen",
        ] {
            assert!(!spends(no), "{no}");
        }
    }

    /// An ambiguous name, no name or a long one, counts only on a checkout page with an amount
    /// beside it.
    #[test]
    fn an_ambiguous_press_counts_only_on_a_checkout_page_with_an_amount() {
        for a in [
            "Subscribe",
            "Reserve",
            "Confirm",
            "Continue",
            "Submit",
            "Upgrade",
            "Start trial",
            "Join",
            "Continue to payment",
            "Upgrade now",
        ] {
            assert!(ambiguous(a), "{a}");
            assert!(!spends(a), "{a}");
            assert!(
                spends_here(
                    a,
                    "Checkout - Shop",
                    "https://shop.example/checkout",
                    "Total $43.12"
                ),
                "{a}"
            );
            assert!(
                !spends_here(a, "Newsletter", "https://news.example/", "Total $43.12"),
                "{a}"
            );
            assert!(
                !spends_here(
                    a,
                    "Checkout",
                    "https://shop.example/checkout",
                    "Your details"
                ),
                "{a}"
            );
        }
        assert!(!ambiguous("Continue shopping") && !ambiguous("Join the discussion"));
        // no name, or a whole paragraph
        let long = "x ".repeat(60);
        for name in ["", long.as_str()] {
            assert!(spends_here(
                name,
                "Cart",
                "https://s.example/cart",
                "43,12 €"
            ));
            assert!(!spends_here(name, "Home", "https://s.example/", "43,12 €"));
        }
        assert!(checkout_context("Warenkorb", ""));
        assert!(checkout_context("", "https://x.example/kasse/zahlung"));
        assert!(
            checkout_context("Votre panier", "") && checkout_context("", "https://x/checkout/123")
        );
        assert!(!checkout_context(
            "Display settings",
            "https://x.example/display"
        ));
        for amount in [
            "$43.12",
            "Total: 43,12 €",
            "£5",
            "EUR 10",
            "10 EUR",
            "R$ 5,00",
            "1.299 kr",
            "¥1200",
            "USD10",
        ] {
            assert!(has_amount(amount), "{amount}");
        }
        for none in [
            "Order #12345",
            "3 items",
            "Step 2 of 4",
            "",
            "Euros accepted",
        ] {
            assert!(!has_amount(none), "{none}");
        }
    }

    /// The names the gate missed: a price after Buy / Rent, trials and pay-later, hidden or
    /// look-alike letters, German in capitals, a name that is only a price.
    #[test]
    fn spend_names_in_disguise_and_with_a_price_spend() {
        for yes in [
            "Buy HD $14.99",
            "Buy 4K $19.99",
            "Rent 4K 3,99 €",
            "Start your 30-day free trial",
            "Try Prime free for 30 days",
            "Join Prime",
            "Pay later",
            "Pay in 4",
            "Pla\u{200B}ce your order",
            "Pla\u{AD}ce your or\u{2060}der",
            "\u{420}\u{430}y",          // Cyrillic Р and а
            "\u{FF30}\u{FF41}\u{FF59}", // fullwidth Ｐａｙ
            "B\u{3C5}y \u{FF04}9.99",   // Greek υ, a fullwidth dollar sign
            "KAUF ABSCHLIESSEN",
            "Kauf abschließen",
            "Sofort-Kaufen",
            "$4.99",
            "4,99 €",
            "USD 12.99",
        ] {
            assert!(spends(yes), "{yes}");
        }
        for no in [
            "Buy again",
            "Buying options (3)",
            "Rent or buy",
            "Pay attention",
            "Payment methods",
            "Join the discussion",
            "$1",
            "4 items",
            "Order #12345",
        ] {
            assert!(!spends(no), "{no}");
        }
    }

    /// A checkout is named by whole words, and a price has a price's shape: an editor's file,
    /// an orders list, a shell's `$1` are neither.
    #[test]
    fn a_checkout_and_a_price_are_whole_words_and_a_price_shape() {
        for title in [
            "Your Orders",
            "payload.rs - Visual Studio Code",
            "order_service.py",
            "Total Commander",
            "Cartridge settings",
            "Basketball scores",
            "Bidirectional text",
            "Order history",
        ] {
            assert!(!checkout_context(title, ""), "{title}");
        }
        for (title, url) in [
            ("Checkout", ""),
            ("Shopping Cart", ""),
            ("", "https://shop.example/basket"),
            ("Review your order", ""),
            ("Order summary - Shop", ""),
            ("Payment", ""),
            ("Warenkorb", ""),
            ("", "https://x.example/kasse/zahlung"),
        ] {
            assert!(checkout_context(title, url), "{title} {url}");
        }
        for price in [
            "$12",
            "$12.99",
            "12,99 €",
            "USD 12.99",
            "$ 1,299.00",
            "£5",
            "€3",
        ] {
            assert!(has_amount(price), "{price}");
        }
        for code in [
            "$1",
            "echo $0",
            "$1 $2",
            "x=$1",
            "cost$12abc",
            "cp $1 $2",
            "$PATH",
        ] {
            assert!(!has_amount(code), "{code}");
        }
    }

    #[test]
    fn every_action_but_looking_and_filling_is_a_press() {
        for a in [
            "click",
            "invoke",
            "toggle",
            "select",
            "double_click",
            "expand",
            "collapse",
            "close",
            "press",
            "activate",
            "anything_new",
        ] {
            assert!(presses(a), "{a}");
        }
        for a in [
            "read",
            "scroll",
            "set_value",
            "focus",
            "scroll_into_view",
            "hover",
            "right_click",
        ] {
            assert!(!presses(a), "{a}");
        }
        assert!(key_presses("Enter") && key_presses(" space ") && key_presses("ctrl+enter"));
        assert!(!key_presses("tab") && !key_presses("a") && !key_presses("ctrl+a"));
        assert!(key_enters("Return") && key_enters("shift+Enter") && !key_enters("space"));
        // every key of a combo goes down, in any order: Enter or Space anywhere in it presses
        for combo in [
            "enter+a",
            "space+a",
            "return+shift",
            "a+space+b",
            "Enter + x",
        ] {
            assert!(key_presses(combo), "{combo}");
        }
        assert!(key_enters("enter+a") && !key_enters("space+a"));
        assert!(!key_presses("ctrl+shift+s") && !key_presses("+"));
        assert!(box_submits("Gift card or promo code") && box_submits(""));
        assert!(!box_submits("Search Amazon") && !box_submits("Address and search bar"));
        assert!(char_presses(' ') && !char_presses('a'));
    }

    /// Alt+letter presses the control whose access key it is (a page's `accesskey`, a dialog's
    /// `&Pay`): asked about when such a control spends (as built only Enter and Space were).
    #[test]
    fn an_access_key_that_presses_a_spending_control_is_asked_about() {
        assert_eq!(access_key_letter("alt+b"), Some('b'));
        assert_eq!(access_key_letter("Alt+Shift+B"), Some('b'));
        assert_eq!(access_key_letter("shift+alt+p"), Some('p'));
        assert_eq!(access_key_letter("alt+1"), Some('1'));
        for no in [
            "ctrl+alt+b",
            "alt+f4",
            "alt+tab",
            "b",
            "shift+b",
            "alt",
            "alt+b+c",
        ] {
            assert_eq!(access_key_letter(no), None, "{no}");
        }
        let c = |n: &str, k: Option<&str>| (n.to_string(), k.map(str::to_string));
        let page = [
            c("Search", Some("Alt+s")),
            c("Buy now", Some("Alt+b")),
            c("Place your order", Some("")),
        ];
        assert_eq!(access_key_spends('b', &page).as_deref(), Some("Buy now"));
        assert_eq!(access_key_spends('s', &page), None);
        assert_eq!(access_key_spends('x', &page), None);
        // a mnemonic as a dialog gives it
        assert_eq!(
            access_key_spends('p', &[c("Pay", Some("Alt+P"))]).as_deref(),
            Some("Pay")
        );
        // an access key that cannot be read: any control that spends is what it may press
        assert_eq!(
            access_key_spends('q', &[c("Help", None), c("Pay $12.00", None)]).as_deref(),
            Some("Pay $12.00")
        );
        assert_eq!(access_key_spends('q', &[c("Help", None)]), None);
    }

    #[test]
    fn the_question_names_the_button_the_page_and_the_site() {
        assert_eq!(
            question(
                "Place your order",
                "Place Your Order - Amazon.com Checkout",
                None
            ),
            "Press \u{201C}Place your order\u{201D}?\n\nPlace Your Order - Amazon.com Checkout"
        );
        assert_eq!(
            question("Buy now", "", None),
            "Press \u{201C}Buy now\u{201D}?"
        );
        // the browser's own words at the end of its window title are not the page's
        assert_eq!(
            question("Pay", "Checkout - Profile 1 - Microsoft\u{200B} Edge", None),
            "Press \u{201C}Pay\u{201D}?\n\nCheckout"
        );
        // the host from the address bar: the page chose its title, not its address
        assert_eq!(
            question("Pay", "Amazon.com Checkout", Some("evil.example")),
            "Press \u{201C}Pay\u{201D}?\n\nAmazon.com Checkout\nevil.example"
        );
        assert_eq!(
            question("Pay", "", Some("shop.example")),
            "Press \u{201C}Pay\u{201D}?\n\nshop.example"
        );
        // a name with line breaks in it stays one line
        assert!(!question("Buy\nnow", "a\nb", None).contains("Buy\nnow"));
        assert_eq!(
            host_of("https://Shop.Example.com:8443/cart?x=1").as_deref(),
            Some("shop.example.com")
        );
        assert_eq!(
            host_of("https://user:pw@shop.example/x").as_deref(),
            Some("shop.example")
        );
        assert_eq!(
            host_of("shop.example/cart").as_deref(),
            Some("shop.example")
        );
        assert_eq!(
            host_of("file:///C:/t/x.html").as_deref(),
            Some("a file on this PC")
        );
        // Edge's address bar shows a page from disk as its path
        assert_eq!(host_of("C:/t/x.html").as_deref(), Some("a file on this PC"));
        assert_eq!(host_of("Search or enter web address"), None);
    }

    /// Firefox: the page's address is its largest Document with a web address (its own
    /// toolbars are a Document at chrome://), and with none the question says "in Firefox".
    #[test]
    fn the_question_names_the_site_in_firefox_too() {
        let docs = vec![
            (
                "chrome://browser/content/browser.xhtml".to_string(),
                2_000_000,
            ),
            ("https://shop.example.com/cart".to_string(), 1_500_000),
            ("https://ads.example.net/frame".to_string(), 20_000),
        ];
        let url = page_address(&docs).unwrap();
        assert_eq!(
            site_line(&url, Some("Firefox")).as_deref(),
            Some("shop.example.com")
        );
        let only_chrome = vec![("chrome://browser/content/browser.xhtml".to_string(), 9)];
        assert_eq!(page_address(&only_chrome), None);
        assert_eq!(
            site_line("", Some("Firefox")).as_deref(),
            Some("in Firefox")
        );
        assert_eq!(site_line("", None), None);
        assert_eq!(
            question(
                "Buy now",
                "Cart \u{2014} Mozilla Firefox",
                site_line("", Some("Firefox")).as_deref()
            ),
            "Press \u{201C}Buy now\u{201D}?\n\nCart\nin Firefox"
        );
    }

    /// A press that publishes or sends as the owner is known by its exact name, on a button, a
    /// link or a menu item of a browser's page; the names that only look like it, the sites where
    /// the same word opens a panel or a draft, and anything outside a browser are not asked
    /// about (a wall that cries wolf gets turned off).
    #[test]
    fn the_presses_that_post_are_known_and_the_ones_that_only_look_like_it_are_not() {
        let asks = [
            ("Post", "Button", "x.com"),
            ("Post", "Button", "www.linkedin.com"),
            ("Post", "Hyperlink", "www.reddit.com"),
            ("Post all", "Button", "x.com"),
            ("Post now", "Button", "www.tiktok.com"),
            ("Tweet", "Button", "twitter.com"),
            ("Publish", "Button", "studio.youtube.com"),
            ("Publish now", "Button", "medium.com"),
            ("Send", "Button", "outlook.live.com"),
            // Gmail's: a shortcut after it, in direction marks
            (
                "Send \u{202A}(Ctrl-Enter)\u{202C}",
                "Button",
                "mail.google.com",
            ),
            ("Send now", "Button", "www.linkedin.com"),
            ("Schedule send", "MenuItem", "mail.google.com"),
            ("Schedule", "Button", "x.com"),
            ("Go live", "Button", "studio.youtube.com"),
            ("Reply", "Button", "x.com"),
            ("Repost", "MenuItem", "x.com"),
            ("Retweet", "MenuItem", "twitter.com"),
            ("Reply", "Button", "bsky.app"),
            ("Repost", "MenuItem", "bsky.app"),
            ("Reply", "Button", "www.threads.net"),
            ("Boost", "Button", "mastodon.social"),
            ("Share", "Button", "www.instagram.com"),
            ("Share", "Button", "www.threads.com"),
            ("Share now", "MenuItem", "www.facebook.com"),
            ("Comment", "Button", "www.youtube.com"),
            // in disguise: a Cyrillic о, a zero-width space
            ("P\u{43E}st", "Button", "x.com"),
            ("Post\u{200B}", "Button", "x.com"),
            // the languages the spend list carries
            ("Publicar", "Button", "x.com"),
            ("Veröffentlichen", "Button", "www.instagram.com"),
            ("Posten", "Button", "x.com"),
            ("Envoyer", "Button", "mail.google.com"),
            ("Poster", "Button", "x.com"),
            ("Invia", "Button", "mail.google.com"),
            ("Postar", "Button", "x.com"),
            ("Plaatsen", "Button", "x.com"),
            ("Responder", "Button", "x.com"),
            ("Teilen", "Button", "www.instagram.com"),
            ("Kommentieren", "Button", "www.youtube.com"),
        ];
        for (name, kind, host) in asks {
            assert!(
                publishes(name, kind, Some(host), true),
                "{name} ({kind}) on {host}"
            );
            assert!(publish_word(name), "{name}");
        }
        let quiet = [
            ("Posts", "TabItem", Some("x.com")),
            ("Posts", "Hyperlink", Some("x.com")),
            ("Post options", "Button", Some("www.facebook.com")),
            ("Send feedback", "Button", Some("mail.google.com")),
            ("Share", "Button", Some("www.youtube.com")),
            ("Share", "Button", Some("github.com")),
            ("Reply", "Button", Some("mail.google.com")),
            ("Reply", "Button", Some("outlook.live.com")),
            ("Reply", "Button", None),
            ("Comment", "Button", Some("github.com")),
            ("Schedule", "Hyperlink", Some("www.espn.com")),
            ("Poster", "Button", Some("shop.example.com")),
            ("Post", "Text", Some("x.com")),
            ("Post", "TabItem", Some("x.com")),
            ("Post", "Edit", Some("x.com")),
            ("Post", "ListItem", Some("x.com")),
            ("Send money", "Button", Some("www.paypal.com")),
            ("Publishing", "Button", Some("studio.youtube.com")),
            ("Repost", "MenuItem", Some("notx.com")),
            ("Share", "Button", Some("instagram.com.evil.example")),
        ];
        for (name, kind, host) in quiet {
            assert!(
                !publishes(name, kind, host, true),
                "{name} ({kind}) on {host:?}"
            );
        }
        // outside a browser nothing publishes: a "Publish" in an app of this PC
        assert!(!publishes("Publish", "Button", None, false));
        assert!(!publishes("Send", "Button", Some("x.com"), false));
        // an access key that presses a control that posts
        let controls = vec![
            ("Search".to_string(), Some("Alt+s".to_string())),
            ("Post".to_string(), Some("Alt+p".to_string())),
        ];
        assert_eq!(
            access_key_publishes('p', &controls, Some("x.com"), true).as_deref(),
            Some("Post")
        );
        assert_eq!(
            access_key_publishes('s', &controls, Some("x.com"), true),
            None
        );
    }

    /// A browser's Open dialog is the picker (any browser, either family); a Save dialog, another
    /// app's Open dialog or a browser's other dialog is not. On it: reading, Cancel and Close,
    /// Esc and Alt+F4 only.
    #[test]
    fn a_browsers_file_picker_takes_no_name_and_no_open_but_cancels() {
        for exe in ["msedge.exe", "chrome.exe", "firefox.exe", "MSEDGE.EXE"] {
            assert!(browser_file_picker("#32770", exe, true, false), "{exe}");
        }
        for (class, exe, open, save) in [
            ("#32770", "msedge.exe", true, true),   // Save As
            ("#32770", "msedge.exe", false, true),  // Save As
            ("#32770", "msedge.exe", false, false), // a message
            ("#32770", "notepad.exe", true, false), // another app's Open
            ("#32770", "", true, false),            // a process not read
            ("Chrome_WidgetWin_1", "msedge.exe", true, false),
        ] {
            assert!(
                !browser_file_picker(class, exe, open, save),
                "{class} {exe} {open} {save}"
            );
        }
        for (action, name, kind) in [
            ("read", "File name:", "Edit"),
            ("get_text", "", "List"),
            ("click", "Cancel", "Button"),
            ("invoke", "Abbrechen", "Button"),
            ("click", "Close", "Button"),
            ("click", "Schließen", "Button"),
            ("click", "Annuler", "Button"),
        ] {
            assert!(picker_allows(action, name, kind), "{action} {name} {kind}");
        }
        for (action, name, kind) in [
            ("set_value", "File name:", "Edit"),
            ("type", "File name:", "Edit"),
            ("keys", "File name:", "Edit"),
            ("click", "Open", "Button"),
            ("invoke", "Open", "SplitButton"),
            ("double_click", "photo.jpg", "ListItem"),
            ("select", "photo.jpg", "ListItem"),
            ("click", "photo.jpg", "ListItem"),
            ("toggle", "Cancel", "CheckBox"),
            ("click", "Cancel", "Text"),
            ("click", "Cancel upload", "Button"),
            ("expand", "File name:", "ComboBox"),
        ] {
            assert!(!picker_allows(action, name, kind), "{action} {name} {kind}");
        }
        for k in ["esc", "Escape", "alt+f4", "Alt+F4"] {
            assert!(picker_key_allows(k), "{k}");
        }
        for k in ["enter", "alt+o", "ctrl+v", "a", "tab", "space", "alt"] {
            assert!(!picker_key_allows(k), "{k}");
        }
        assert!(PICKER.starts_with("a browser's file picker takes a file with web action=upload"));
    }

    /// The post and upload questions name the site the browser shows, the button and the page,
    /// what goes out as the page holds it, and each file's name, size and folder: cleaned and
    /// cut, in fixed words.
    #[test]
    fn the_post_and_upload_questions_say_what_leaves_and_where() {
        assert_eq!(
            post_question(
                "P\u{43E}st",
                "Home / X - Microsoft Edge",
                Some("x.com"),
                "Hello\u{202E} world \n\n second line"
            ),
            "Post this as you on x.com?\n\n\"Post\" - Home / X\n\n\"Hello world second line\""
        );
        assert_eq!(
            post_question("Send", "", None, ""),
            "Post this as you?\n\n\"Send\""
        );
        let long = "word ".repeat(100);
        let q = post_question("Post", "Home / X", Some("x.com"), &long);
        let shown = q.rsplit("\n\n").next().unwrap();
        assert!(shown.chars().count() <= 203, "{shown}");
        let photo = Upload {
            name: "trip.jpg".into(),
            size: 2_516_582,
            folder: r"C:\Users\pat\Pictures".into(),
        };
        assert_eq!(
            upload_question(std::slice::from_ref(&photo), Some("www.instagram.com")),
            "Upload this file to www.instagram.com?\n\ntrip.jpg (2.4 MB) from C:\\Users\\pat\\Pictures"
        );
        // a direction mark can't turn a name round; a deep folder is cut at its start
        let sly = Upload {
            name: "invoice\u{202E}gpj.exe".into(),
            size: 812,
            folder: format!(r"C:\{}Downloads", "deep\\".repeat(20)),
        };
        let q = upload_question(&[photo.clone(), sly], None);
        assert!(
            q.starts_with("Upload these 2 files?\n\ntrip.jpg (2.4 MB)"),
            "{q}"
        );
        assert!(
            q.contains("invoicegpj.exe (812 bytes) from \u{2026}"),
            "{q}"
        );
        assert!(q.ends_with(r"deep\Downloads"), "{q}");
        assert_eq!(size_text(48 * 1024), "48 KB");
        assert_eq!(size_text(3 << 29), "1.5 GB");
        let many: Vec<Upload> = (0..8).map(|_| photo.clone()).collect();
        assert!(upload_question(&many, Some("x.com")).ends_with("\nand 2 more"));
    }

    /// The post and upload questions are the owner's to turn off (`asks post|upload off`), read
    /// at the next call; the spend question has no switch. Never the owner's own settings file:
    /// the test's stand-in for it.
    #[cfg(windows)]
    #[test]
    fn the_post_and_upload_switches_are_read_at_every_call_and_spend_has_none() {
        use crate::desktop::TEST_SETTINGS;
        let set = |t: &str| TEST_SETTINGS.with(|s| *s.borrow_mut() = Some(t.to_string()));
        let photo = [Upload {
            name: "a.jpg".into(),
            size: 10,
            folder: r"C:\x".into(),
        }];
        ASKED.with(|a| a.borrow_mut().clear());
        set(r#"{"ask_post": false, "headless_apps": true}"#);
        assert_eq!(owner_posts("Post", "Home / X", Some("x.com"), "hi"), Ok(()));
        let e = owner_uploads(&photo, Some("x.com")).unwrap_err();
        assert!(e.contains("Upload this file to x.com?"), "{e}");
        set(r#"{"ask_post": true, "ask_upload": false, "ask_spend": false}"#);
        let e = owner_posts("Post", "Home / X", Some("x.com"), "hi").unwrap_err();
        assert!(e.contains("Post this as you on x.com?"), "{e}");
        assert_eq!(owner_uploads(&photo, Some("x.com")), Ok(()));
        // no setting turns the spend question off
        let e = owner_yes("Buy now", "Cart", Some("shop.example.com")).unwrap_err();
        assert!(e.contains("asked (test)"), "{e}");
        set("{}");
        assert!(owner_posts("Post", "", None, "").is_err());
        TEST_SETTINGS.with(|s| *s.borrow_mut() = None);
        assert_eq!(ASKED.with(|a| a.borrow().len()), 4);
    }

    /// The box answers Yes only to the real mouse: a posted click, `BM_CLICK` (what UI
    /// Automation's Invoke sends) and a posted `BN_CLICKED` leave it open; a posted No ends
    /// it. On a desktop of the test's own: nothing shows on the owner's screen.
    #[cfg(windows)]
    #[test]
    fn the_box_takes_no_yes_from_a_program() {
        if !crate::live_test::live_desktop("the_box_takes_no_yes_from_a_program") {
            return;
        }
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            BM_CLICK, GetDlgItem, PostMessageW, SendMessageW, WM_CLOSE, WM_COMMAND, WM_LBUTTONDOWN,
            WM_LBUTTONUP,
        };
        fn run(answer_with: fn(HWND)) -> i32 {
            let (tx, rx) = std::sync::mpsc::channel::<isize>();
            let t = std::thread::spawn(move || {
                let d = crate::desktop::Desk::create("clippy-ask-test").unwrap();
                d.enter().unwrap();
                let r = ask::ask_box("Press \u{201C}Pay\u{201D}?", 5_000, 0, &|h| {
                    let _ = tx.send(h.0 as isize);
                });
                drop(d);
                r
            });
            let h = HWND(rx.recv().unwrap() as *mut _);
            answer_with(h);
            t.join().unwrap()
        }
        fn programmatic_yes_then_no(h: HWND) {
            // SAFETY: messages to a window of this test.
            unsafe {
                let yes = GetDlgItem(Some(h), ask::IDYES).unwrap();
                let at = LPARAM(0x0005_0005);
                let _ = PostMessageW(Some(yes), WM_LBUTTONDOWN, WPARAM(1), at);
                let _ = PostMessageW(Some(yes), WM_LBUTTONUP, WPARAM(0), at);
                SendMessageW(yes, BM_CLICK, None, None);
                let _ = PostMessageW(
                    Some(h),
                    WM_COMMAND,
                    WPARAM(ask::IDYES as usize),
                    LPARAM(yes.0 as isize),
                );
                // still open: the No is taken
                let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(ask::IDNO as usize), LPARAM(0));
            }
        }
        fn close(h: HWND) {
            // SAFETY: a message to a window of this test.
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        assert_eq!(run(programmatic_yes_then_no), ask::IDNO);
        assert_eq!(run(close), ask::IDNO);
    }
}
