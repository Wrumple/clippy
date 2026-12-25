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

/// The address of the page a browser window shows among its Documents (`(value, area)`,
/// pure): the largest that is not the browser's own interface (Firefox's window, a docked pane
/// of its developer tools), whatever its address: a web page, a file, or one of the browser's
/// own pages (`about:logins`), which the lent browser's wall must see. [`page_address`] takes
/// web and file pages only, and would take a web frame inside `about:addons` for the page.
pub fn shown_page(docs: &[(String, i64)]) -> Option<String> {
    docs.iter()
        .filter(|(v, a)| *a > 0 && !v.trim().is_empty() && !browser_ui_doc(v) && !devtools_url(v))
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

/// Every letter or digit in an access-key combo: Alt or Alt+Shift with one or more letters or
/// digits (a page's `accesskey`, a dialog's `&Pay` mnemonic presses its control with no focus on
/// it). Empty when Ctrl or Win is present (Ctrl+Alt is AltGr, a character). Preserves all
/// non-modifier keys so appending another key (e.g. `alt+shift+k+capslock`) cannot bypass checks.
pub fn access_key_letters(combo: &str) -> Vec<char> {
    let keys = keys_of(combo);
    let alt = |k: &str| matches!(k, "alt" | "menu" | "lalt" | "ralt" | "leftalt" | "rightalt");
    let shift = |k: &str| {
        matches!(
            k,
            "shift" | "lshift" | "rshift" | "leftshift" | "rightshift"
        )
    };
    let other_mod = |k: &str| {
        matches!(
            k,
            "ctrl"
                | "control"
                | "lctrl"
                | "rctrl"
                | "leftctrl"
                | "rightctrl"
                | "win"
                | "lwin"
                | "rwin"
                | "windows"
                | "meta"
                | "super"
                | "cmd"
        )
    };
    if !keys.iter().any(|k| alt(k)) || keys.iter().any(|k| other_mod(k)) {
        return Vec::new();
    }
    keys.iter()
        .filter(|k| !alt(k) && !shift(k))
        .filter_map(|k| {
            let mut cs = k.chars();
            match (cs.next(), cs.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
                _ => None,
            }
        })
        .collect()
}

/// The first letter of an access-key combo ([`access_key_letters`]).
pub fn access_key_letter(combo: &str) -> Option<char> {
    access_key_letters(combo).into_iter().next()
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

/// Whether a key combo holds Shift (Shift+Enter: a line break in a chat's box) (pure).
pub fn with_shift(combo: &str) -> bool {
    keys_of(combo).iter().any(|k| {
        matches!(
            k.as_str(),
            "shift" | "lshift" | "rshift" | "leftshift" | "rightshift"
        )
    })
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
    (&["reply"], &["youtube.com"]),
    (&["comment", "reply"], &["reddit.com"]),
    (&["comment", "reply", "repost"], &["linkedin.com"]),
    (
        &[
            "comment",
            "close with comment",
            "submit review",
            "create pull request",
            "submit new issue",
        ],
        &["github.com"],
    ),
    (
        &["send to everyone now", "send to everyone"],
        &["substack.com"],
    ),
];

/// The sites where Enter in a box sends a message (a chat): `(host, path prefix)`; a host
/// matches itself and its subdomains, an empty prefix any page of it.
const ENTER_SENDS: &[(&str, &str)] = &[
    ("discord.com", ""),
    ("app.slack.com", ""),
    ("web.whatsapp.com", ""),
    ("web.telegram.org", ""),
    ("www.messenger.com", ""),
    ("teams.microsoft.com", ""),
    ("teams.live.com", ""),
    ("chat.google.com", ""),
    ("x.com", "/messages"),
    ("instagram.com", "/direct"),
    ("linkedin.com", "/messaging"),
    ("facebook.com", "/messages"),
];

/// Whether a bare Enter (or Ctrl+Enter) in a box of the page at `url` sends what the box holds
/// as the owner: a chat site of [`ENTER_SENDS`] (pure).
pub fn enter_sends(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    let rest = low.split_once("://").map_or(low.as_str(), |(_, r)| r);
    let (host, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let path = path.split(['?', '#']).next().unwrap_or("/");
    ENTER_SENDS.iter().any(|(site, prefix)| {
        on_site(host, site)
            && (prefix.is_empty() || path == *prefix || path.starts_with(&format!("{prefix}/")))
    })
}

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
    // a Group / Custom / ListItem is a `div` a site made a button without its role: what is
    // pressed itself (a tab of "Posts" is a TabItem, its words a Text: never)
    if !browser
        || !matches!(
            kind,
            "Button" | "SplitButton" | "Hyperlink" | "MenuItem" | "Group" | "Custom" | "ListItem"
        )
    {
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
    // no address to tell the site by (an app-mode window): any site's name counts
    let Some(host) = host.map(str::trim).filter(|h| !h.is_empty()) else {
        return PUBLISHES_ON
            .iter()
            .any(|(names, _)| names.contains(&n.as_str()));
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
pub fn post_question(
    button: &str,
    title: &str,
    host: Option<&str>,
    outgoing: &str,
    mail: &[String],
) -> String {
    let head = match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => format!("Post this as you on {}?", crate::util::clip(h, 80)),
        None => "Post this as you?".to_string(),
    };
    let button = crate::util::clip(&crate::reader::tidy(&as_shown(button)), 60);
    let page = crate::util::clip(&as_shown(&page_title(title)), 100);
    let q = if page.is_empty() {
        format!("{head}\n\n\"{button}\"")
    } else {
        format!("{head}\n\n\"{button}\" - {page}")
    };
    with_outgoing(q, outgoing, mail)
}

/// What the owner is asked before Enter sends a message on a chat site ([`enter_sends`]):
/// the site, the page, and what goes out (pure).
pub fn send_question(title: &str, host: Option<&str>, outgoing: &str) -> String {
    let head = match host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(h) => format!("Send this as you on {}?", crate::util::clip(h, 80)),
        None => "Send this as you?".to_string(),
    };
    let page = crate::util::clip(&as_shown(&page_title(title)), 100);
    let q = if page.is_empty() {
        head
    } else {
        format!("{head}\n\n{page}")
    };
    with_outgoing(q, outgoing, &[])
}

/// A question with what goes out under it: a mail's To / Subject lines, then its text
/// ([`outgoing_shown`]).
fn with_outgoing(mut q: String, outgoing: &str, mail: &[String]) -> String {
    let out = outgoing_shown(outgoing);
    if mail.is_empty() && out.is_empty() {
        return q;
    }
    q.push_str("\n\n");
    for line in mail {
        q.push_str(&crate::util::clip(&as_shown(line), 90));
        q.push('\n');
    }
    if !out.is_empty() {
        q.push_str(&out);
    }
    q.trim_end().to_string()
}

/// What goes out as the box shows it, in quotes: all of it up to 240 characters, else its first
/// 150 and last 80 with "…" between and how long it is: `"<head>…<tail>" (1,840 characters)`
/// (pure).
pub fn outgoing_shown(text: &str) -> String {
    let t = crate::reader::tidy(&as_shown(text));
    let chars: Vec<char> = t.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    if chars.len() <= 240 {
        return format!("\"{t}\"");
    }
    let head: String = chars[..150].iter().collect();
    let tail: String = chars[chars.len() - 80..].iter().collect();
    format!(
        "\"{}…{}\" ({} characters)",
        head.trim_end(),
        tail.trim_start(),
        thousands(chars.len())
    )
}

/// A count with thousands marked: 1,840 (pure).
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Which line of a mail a box of the page is, by its name: "To" (the recipients) or "Subject",
/// in the languages the post words cover (pure).
pub fn mail_field(name: &str) -> Option<&'static str> {
    let n = words(name);
    const TO: &[&str] = &[
        "to",
        "recipients",
        "to recipients",
        "para",
        "an",
        "à",
        "a",
        "aan",
        "destinatarios",
        "destinataires",
        "empfänger",
        "destinatari",
        "ontvangers",
    ];
    const SUBJECT: &[&str] = &[
        "subject",
        "add a subject",
        "asunto",
        "assunto",
        "betreff",
        "objet",
        "oggetto",
        "onderwerp",
    ];
    if TO.contains(&n.as_str()) {
        Some("To")
    } else if SUBJECT.contains(&n.as_str()) {
        Some("Subject")
    } else {
        None
    }
}

/// How long ago something was, as a refusal says it: "40 s", "3 min" (pure).
pub fn ago_text(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", s / 60)
    }
}

/// How long a No to a post or an upload holds: the same question is not asked again.
pub const NO_HOLDS: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// The questions the owner said no to (or let run out), with when: a post by its host and
/// button, an upload by its host and files.
static SAID_NO: std::sync::Mutex<Vec<(String, std::time::Instant)>> =
    std::sync::Mutex::new(Vec::new());

/// How long ago the owner said no to the question `key`, while that No holds ([`NO_HOLDS`]).
pub fn said_no(key: &str, now: std::time::Instant) -> Option<std::time::Duration> {
    let mut list = SAID_NO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|(_, at)| now.saturating_duration_since(*at) < NO_HOLDS);
    list.iter()
        .find(|(k, _)| k == key)
        .map(|(_, at)| now.saturating_duration_since(*at))
}

/// Remember the owner's No (or no answer) to the question `key`.
pub fn remember_no(key: &str, now: std::time::Instant) {
    let mut list = SAID_NO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|(k, _)| k != key);
    list.push((key.to_string(), now));
}

/// The key of a post question: the site and the button, as the owner would tell them apart.
pub fn post_key(host: Option<&str>, button: &str) -> String {
    format!("post|{}|{}", host.unwrap_or(""), words(button))
}

/// The key of an upload question: the site and the files (their full paths, in order).
pub fn upload_key(host: Option<&str>, files: &[String]) -> String {
    format!(
        "upload|{}|{}",
        host.unwrap_or(""),
        files.join("|").to_lowercase()
    )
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
/// process (`exe`, its file name; None when it can't be read, then the browser whose window
/// owns the dialog, `owner_exe`) that has no Save dialog's File name box (1001). It fails
/// closed: a dialog still building itself (neither box yet) is the picker until it has the
/// Save box, so a download's Save As works as before once it is built (pure).
pub fn browser_file_picker(
    class: &str,
    exe: Option<&str>,
    owner_exe: Option<&str>,
    save_box: bool,
) -> bool {
    let browser = |e: Option<&str>| e.is_some_and(|e| crate::private::family_of_name(e).is_some());
    class == "#32770" && !save_box && (browser(exe) || (exe.is_none() && browser(owner_exe)))
}

/// Every normalized modifier+key combination a combo presses: modifiers first in one order
/// paired with EACH non-modifier key, lower case (`Ctrl+Shift+W`, `shift+control+w` alike).
/// Preserving every non-modifier key ensures appending a benign key (`f12+capslock`,
/// `ctrl+w+capslock`) never overwrites a gated key (pure).
fn combos(k: &str) -> Vec<String> {
    let mut mods: Vec<&str> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for p in keys_of(k) {
        match p.as_str() {
            "ctrl" | "control" | "lctrl" | "rctrl" | "leftctrl" | "rightctrl" => mods.push("ctrl"),
            "alt" | "menu" | "lalt" | "ralt" | "leftalt" | "rightalt" => mods.push("alt"),
            "shift" | "lshift" | "rshift" | "leftshift" | "rightshift" => mods.push("shift"),
            "win" | "lwin" | "rwin" | "windows" | "meta" | "super" | "cmd" => mods.push("win"),
            other => keys.push(other.to_string()),
        }
    }
    mods.sort_unstable();
    mods.dedup();
    if keys.is_empty() {
        return vec![mods.join("+")];
    }
    keys.into_iter()
        .map(|key| {
            let mut parts: Vec<&str> = mods.clone();
            parts.push(&key);
            parts.join("+")
        })
        .collect()
}

/// Whether a key combo hands the front to another window by Windows' own keys (pure): any
/// Windows-key combo (Win opens Start, Win+1 brings an app forward), Alt+Tab, Alt+Esc, Ctrl+Esc
/// and Alt+F4 (the window goes and the next comes forward). On the owner's screen it may only
/// end a list: a key after it would land in a window no check looked at.
pub fn switches_window(combo: &str) -> bool {
    let keys = keys_of(combo);
    let any = |names: &[&str]| keys.iter().any(|k| names.contains(&k.as_str()));
    let win = any(&["win", "lwin", "rwin", "windows", "meta", "super", "cmd"])
        || keys
            .iter()
            .any(|k| matches!(crate::input::vk_of(k), Some(0x5B | 0x5C)));
    let alt = any(&["alt", "menu", "lalt", "ralt", "leftalt", "rightalt"]);
    let ctrl = any(&["ctrl", "control", "lctrl", "rctrl", "leftctrl", "rightctrl"]);
    let esc = any(&["esc", "escape"]);
    win || (alt && (esc || any(&["tab", "f4"]))) || (ctrl && esc)
}

/// The first key of `list` that hands the front to another window with keys after it (pure).
pub fn switch_before_end(list: &[String]) -> Option<&str> {
    let n = list.len();
    list.iter()
        .take(n.saturating_sub(1))
        .find(|k| switches_window(k))
        .map(String::as_str)
}

/// Whether a key closes a tab or the window of a browser of `family`, quits it, or brings a
/// closed tab or window back: never sent to the owner's lent browser (pure). Both families:
/// Ctrl+W, Ctrl+Shift+W, Ctrl+F4, Alt+F4, Ctrl+Shift+T, Ctrl+Q, Ctrl+Shift+Q; Opera's Exit is
/// Ctrl+Shift+X; Firefox's Ctrl+Shift+N reopens a closed window.
pub fn closes_browser_key(k: &str, family: crate::private::Family) -> bool {
    use crate::private::Family;
    combos(k).iter().any(|c| {
        matches!(
            c.as_str(),
            "ctrl+w"
                | "ctrl+shift+w"
                | "ctrl+f4"
                | "alt+f4"
                | "ctrl+shift+t"
                | "ctrl+q"
                | "ctrl+shift+q"
        ) || match family {
            Family::Chromium => c == "ctrl+shift+x",
            Family::Gecko => c == "ctrl+shift+n",
        }
    })
}

/// Whether a key opens the developer tools of a browser of `family`, or one of their panes
/// (pure). Chromium: F12, Ctrl+Shift+I, J, C. Firefox: those, Ctrl+Shift+K (console),
/// E (network), M (responsive design), Z (debugger), Ctrl+Alt+Shift+I (browser toolbox),
/// Shift+F5, Shift+F7, Shift+F9 (performance, style editor, storage).
pub fn opens_devtools_key(k: &str, family: crate::private::Family) -> bool {
    combos(k).iter().any(|c| {
        matches!(
            c.as_str(),
            "f12" | "ctrl+shift+i" | "ctrl+shift+j" | "ctrl+shift+c"
        ) || (family == crate::private::Family::Gecko
            && matches!(
                c.as_str(),
                "ctrl+shift+k"
                    | "ctrl+shift+e"
                    | "ctrl+shift+m"
                    | "ctrl+shift+z"
                    | "alt+ctrl+shift+i"
                    | "shift+f5"
                    | "shift+f7"
                    | "shift+f9"
            ))
    })
}

/// Whether a key focuses a browser's address bar (pure): Ctrl+L, Alt+D, F6, Shift+F6.
pub fn focuses_address_bar_key(k: &str) -> bool {
    combos(k)
        .iter()
        .any(|c| matches!(c.as_str(), "ctrl+l" | "alt+d" | "f6" | "shift+f6"))
}

/// Whether a key pastes (pure).
pub fn pastes_key(k: &str) -> bool {
    combos(k).iter().any(|c| {
        matches!(
            c.as_str(),
            "ctrl+v" | "shift+insert" | "ctrl+shift+v" | "shift+ins"
        )
    })
}

/// What clippy says of a browser's developer tools.
pub const DEVTOOLS: &str = "that is the browser's developer tools: clippy doesn't open or use them (what is typed there runs in the page, signed in, past every question). Read the page with web action=read and press its own controls";

/// What clippy says when a file or a picture would be pasted or dropped into a page.
pub const PASTE: &str = "a file or a picture goes into a page with web action=upload ref=<the page's control> file=<path> (the owner is asked): it is not pasted or dropped there";

/// Whether a page's address is a browser's developer tools (pure): Chromium's `devtools://`
/// and its `<browser>://inspect` page (which opens them on any tab), Firefox's own
/// (`chrome://devtools/`, `about:devtools...`, `about:debugging`).
pub fn devtools_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    if u.starts_with("devtools://")
        || u.starts_with("chrome-devtools://")
        || u.starts_with("chrome://devtools/")
        || u.starts_with("about:devtools")
        || u.starts_with("about:debugging")
    {
        return true;
    }
    // chrome://inspect, edge://inspect, brave://inspect/#devices
    u.split_once("://").is_some_and(|(scheme, rest)| {
        BROWSER_SCHEMES.contains(&scheme)
            && (rest == "inspect" || rest.starts_with("inspect/") || rest.starts_with("inspect#"))
    })
}

/// Whether a browser window's title is its developer tools' own window ("DevTools - ...",
/// Firefox's "Developer Tools - ...", its Browser Toolbox and Browser Console) (pure).
pub fn devtools_title(title: &str) -> bool {
    let t = title.trim();
    t == "DevTools"
        || t.starts_with("DevTools - ")
        || t.starts_with("Developer Tools - ")
        || t.starts_with("Developer Tools \u{2014} ")
        || t.starts_with("Browser Toolbox")
        || t.starts_with("Multiprocess Browser Toolbox")
        || t == "Browser Console"
        || t.starts_with("Browser Console - ")
        || t.starts_with("Browser Console \u{2014} ")
}

/// The address schemes of browsers' own pages (settings, passwords, history, extensions).
const BROWSER_SCHEMES: &[&str] = &[
    "chrome",
    "edge",
    "brave",
    "vivaldi",
    "opera",
    "whale",
    "arc",
    "yandex",
    "browser",
    "thorium",
    "chrome-extension",
    "moz-extension",
    "extension",
    "chrome-untrusted",
    "chrome-search",
    "devtools",
    "chrome-devtools",
    "resource",
];

/// Whether an address is a browser's own page, not a web page (pure): `about:` (but
/// `about:blank`), `chrome://`, `edge://`, `brave://`, `vivaldi://`, `opera://`, an
/// extension's page, a password manager's page under any name. In the owner's lent browser
/// clippy neither reads nor acts on such a tab: it holds their settings, saved passwords,
/// history, extensions.
pub fn browser_page(url: &str) -> bool {
    let mut u = url.trim().to_ascii_lowercase();
    while let Some(inner) = u.strip_prefix("view-source:") {
        u = inner.to_string();
    }
    if u.is_empty() {
        return false;
    }
    if let Some(rest) = u.strip_prefix("about:") {
        let what = rest.split(['?', '#']).next().unwrap_or("");
        return what != "blank";
    }
    if let Some((scheme, _)) = u.split_once(':')
        && BROWSER_SCHEMES.contains(&scheme)
    {
        return true;
    }
    // a browser maker's password manager on the web
    let authority = u
        .split_once("://")
        .map_or("", |(_, r)| r)
        .split(['/', '\\', '?', '#'])
        .next()
        .unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') {
        host_port
    } else {
        host_port.split_once(':').map_or(host_port, |(h, _)| h)
    }
    .trim_end_matches('.');
    matches!(host, "passwords.google.com" | "passwords.google")
}

/// Whether an address is a browser's new-tab or start page (pure): its shortcuts and a search
/// box, none of the owner's settings or passwords; Chrome's is drawn with frames of its own
/// (`chrome-untrusted://new-tab-page/one-google-bar`), which are of it. A window of the lent
/// browser there leaves the rest of it lent ([`walls_lent_browser`]); the tab itself is still
/// not read.
pub fn start_page(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    let page = u
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/');
    if matches!(
        page,
        "about:blank"
            | "about:newtab"
            | "about:home"
            | "about:privatebrowsing"
            | "about:welcome"
            | "chrome://vivaldi-webui/startpage"
    ) {
        return true;
    }
    let Some((scheme, rest)) = page.split_once("://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    matches!(
        scheme,
        "chrome" | "chrome-untrusted" | "edge" | "brave" | "vivaldi" | "opera"
    ) && matches!(
        host,
        "newtab" | "new-tab-page" | "new-tab-page-third-party" | "startpage"
    )
}

/// Whether a window of the owner's lent browser at `url` makes the whole browser private
/// again (pure): one of its own pages ([`browser_page`]) that is not its new-tab or start page
/// ([`start_page`]).
pub fn walls_lent_browser(url: &str) -> bool {
    browser_page(url) && !start_page(url)
}

/// Whether a window of the owner's lent browser makes the browser private again (pure), from
/// the addresses it shows (its page's, its address bar's; empty ones left out) and whether it
/// has a page area (a Chromium window's render child, any Firefox window): one of its own
/// pages does; a window with a page area whose address can't be read does too (can't tell is
/// no); a menu or a tooltip (no page area, no address) doesn't.
pub fn lent_window_walls(addresses: &[String], page_area: bool) -> bool {
    if addresses.is_empty() {
        return page_area;
    }
    addresses.iter().any(|a| walls_lent_browser(a))
}

/// What clippy says of a browser's own page in the owner's lent browser.
pub const BROWSER_PAGE: &str = "that tab is one of the browser's own pages (settings, passwords, history, extensions): clippy doesn't read or use those in the owner's browser. Open a web page in it with web action=open url=... window=...";

/// Whether a Document's address is a browser's own interface, never a page (pure): Firefox
/// draws its window as a document (`chrome://browser/content/browser.xhtml`), Vivaldi as an
/// extension's page.
pub fn browser_ui_doc(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("chrome://browser/content/")
        || u.starts_with("chrome://global/content/")
        || u.starts_with("chrome-extension://mpognobbkildjkofajifpdfhcoklimli/")
}

/// A menu item's or button's name as words, without the shortcut a menu shows after a tab
/// ("Paste\tCtrl+V") (pure).
fn menu_words(name: &str) -> String {
    words(name.split('\t').next().unwrap_or(name))
}

/// Whether a menu item or button of a browser opens its developer tools (pure).
pub fn opens_devtools_item(name: &str, kind: &str) -> bool {
    matches!(kind, "MenuItem" | "Button" | "SplitButton")
        && matches!(
            menu_words(name).as_str(),
            "developer tools"
                | "web developer tools"
                | "open developer tools"
                | "devtools"
                | "inspect"
                | "inspect element"
                | "inspect accessibility properties"
                | "browser console"
                | "browser toolbox"
                | "multiprocess browser toolbox"
                | "remote debugging"
                | "responsive design mode"
        )
}

/// Whether a menu item or button of a browser's own frame (not a page) opens one of the
/// browser's own pages: its settings, saved passwords, extensions or add-ons, history,
/// downloads, bookmarks manager (pure). In the owner's lent browser it is not pressed.
pub fn opens_browser_page_item(name: &str, kind: &str) -> bool {
    matches!(
        kind,
        "MenuItem" | "Button" | "SplitButton" | "ListItem" | "Hyperlink"
    ) && {
        // "History (Ctrl+H)" is History; "Settings and more (Alt+F)" (Edge's menu) is not one
        let n = menu_words(name.split('(').next().unwrap_or(name));
        [
            "settings",
            "options",
            "preferences",
            "passwords",
            "password manager",
            "google password manager",
            "passwords and autofill",
            "autofill and passwords",
            "logins and passwords",
            "extensions",
            "manage extensions",
            // (`words` reads "Add-ons" as "add ons")
            "add ons and themes",
            "add ons",
            "history",
            "show full history",
            "manage history",
            "downloads",
            "manage downloads",
            "bookmark manager",
            "bookmarks manager",
            "manage bookmarks",
            "favorites",
            "manage favorites",
            "wallet",
            "privacy and security",
            "clear browsing data",
            "delete browsing data",
            "sync",
            "profiles",
            "manage profiles",
        ]
        .contains(&n.as_str())
    }
}

/// Whether a control of a browser's own frame (its tab strip, title bar, menu: not a page)
/// closes a tab or the window, by its name: "Close", "Close tab", "Close window", "Close other
/// tabs" (pure).
pub fn closes_from_frame(name: &str, kind: &str) -> bool {
    matches!(kind, "Button" | "MenuItem" | "SplitButton") && {
        let n = menu_words(name);
        n == "close" || n.starts_with("close ") || n == "exit" || n.starts_with("quit")
    }
}

/// Whether a menu item pastes (a page's or the browser's context menu) (pure).
pub fn paste_item(name: &str, kind: &str) -> bool {
    matches!(kind, "MenuItem" | "Button") && {
        let n = menu_words(name);
        n == "paste" || n.starts_with("paste ")
    }
}

/// Why `path` is not a plain local file's path, before anything on the disk is touched: a
/// network or device path (`\\host\...`, `\\?\...`, `\\.\...`, `//host/...`), a path that
/// is not a drive letter's (`C:\...`), a shortcut (`.lnk`, `.url`) (pure). The drive's kind is
/// looked at after this.
pub fn upload_path_refusal(path: &str) -> Option<String> {
    let p = path.trim();
    if p.starts_with("\\\\") || p.starts_with("//") || p.starts_with("\\/") || p.starts_with("/\\")
    {
        return Some(format!(
            "{p}: a network or device path: give a file on this PC's own drives (C:\\...)"
        ));
    }
    let b = p.as_bytes();
    let drive =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if !drive {
        return Some(format!("{p}: give the full path (C:\\...)"));
    }
    if p.contains(['"', '*', '?', '<', '>', '|']) || p[2..].contains(':') {
        return Some(format!("{p}: not a file's path"));
    }
    let low = p.to_ascii_lowercase();
    if low.ends_with(".lnk") || low.ends_with(".url") {
        return Some(format!("{p}: a shortcut: give the file it points to"));
    }
    None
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
pub use ask::{ask, ask_in, owner_posts, owner_sends, owner_uploads, owner_yes};

#[cfg(windows)]
mod ask {
    use super::{Answer, WAIT_MS, question};
    use std::cell::{Cell, RefCell};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CLEARTYPE_QUALITY, CreateCompatibleBitmap, CreateCompatibleDC,
        CreateFontIndirectW, CreatePen, CreateSolidBrush, DRAW_TEXT_FORMAT, DT_CALCRECT, DT_CENTER,
        DT_EDITCONTROL, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC,
        DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, GetDC, GetMonitorInfoW,
        GetTextFaceW, HALFTONE, HDC, HFONT, InvalidateRect, LOGFONTW, MONITOR_DEFAULTTOPRIMARY,
        MONITORINFO, MonitorFromPoint, PAINTSTRUCT, PS_INSIDEFRAME, ReleaseDC, RoundRect, SRCCOPY,
        SelectObject, SetBkMode, SetBrushOrgEx, SetStretchBltMode, SetTextColor, StretchBlt,
        TRANSPARENT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
    };
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    };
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
    #[cfg(test)]
    thread_local! {
        /// The pictures test's theme and scale in place of the PC's: (light, dpi).
        pub static TEST_FACE: Cell<Option<(bool, i32)>> = const { Cell::new(None) };
    }

    /// The pointer left a window that asked to be told ([`hot`]), as `winuser.h` numbers it.
    const WM_MOUSELEAVE: u32 = 0x02A3;
    /// The box's timers: the one that ends it unanswered, and the one its clock counts by.
    const TIMER_END: usize = 1;
    const TIMER_CLOCK: usize = 2;
    thread_local! {
        static ANSWER: Cell<i32> = const { Cell::new(0) };
        static SHOWN: Cell<u64> = const { Cell::new(0) };
        static ARM: Cell<u64> = const { Cell::new(ARM_MS) };
        /// The Yes button's own window procedure (it is subclassed), and the No button's.
        static YES_PROC: Cell<isize> = const { Cell::new(0) };
        static NO_PROC: Cell<isize> = const { Cell::new(0) };
        /// The left button went down on Yes, from the mouse itself.
        static PRESSED: Cell<bool> = const { Cell::new(false) };
        /// The button the pointer is over ([`IDYES`], [`IDNO`]), 0 for neither.
        static HOT: Cell<i32> = const { Cell::new(0) };
        /// What the box on this thread shows, for its painting.
        static FACE: RefCell<Option<Face>> = const { RefCell::new(None) };
    }

    /// The box's colours (`0xRRGGBB`): those of Windows 11's own dialogs in the owner's theme,
    /// Yes in their accent colour.
    #[derive(Clone, Copy)]
    struct Look {
        /// Behind the question, and behind the buttons.
        top: u32,
        bottom: u32,
        /// The line between the two, and the box's edge.
        line: u32,
        edge: u32,
        /// Behind what is about to go out, and that card's edge.
        card: u32,
        card_edge: u32,
        /// The question; the line under it; the name and the clock.
        text: u32,
        soft: u32,
        faint: u32,
        /// Yes, and the word on it.
        accent: u32,
        on_accent: u32,
        /// No, No under the pointer, and its edge.
        plain: u32,
        plain_hot: u32,
        plain_edge: u32,
    }

    const DARK: Look = Look {
        top: 0x2B2B2B,
        bottom: 0x202020,
        line: 0x1D1D1D,
        edge: 0x454545,
        card: 0x232323,
        card_edge: 0x3A3A3A,
        text: 0xFFFFFF,
        soft: 0xCFCFCF,
        faint: 0x9D9D9D,
        accent: 0x60CDFF,
        on_accent: 0x000000,
        plain: 0x2D2D2D,
        plain_hot: 0x343434,
        plain_edge: 0x3A3A3A,
    };

    const LIGHT: Look = Look {
        top: 0xFFFFFF,
        bottom: 0xF3F3F3,
        line: 0xE5E5E5,
        edge: 0xC8C8C8,
        card: 0xF7F7F7,
        card_edge: 0xE5E5E5,
        text: 0x1B1B1B,
        soft: 0x5F5F5F,
        faint: 0x8A8A8A,
        accent: 0x005FB8,
        on_accent: 0xFFFFFF,
        plain: 0xFBFBFB,
        plain_hot: 0xF6F6F6,
        plain_edge: 0xD4D4D4,
    };

    /// The box's width and its margin, in 96-dpi units.
    const WIDTH: i32 = 448;
    const PAD: i32 = 24;

    /// What the box shows and where: made once as it opens, read at every painting.
    struct Face {
        look: Look,
        /// Device pixels in 96 units.
        dpi: i32,
        /// The question's font, the font of the rest, and the small one of the name and clock.
        title: HFONT,
        body: HFONT,
        small: HFONT,
        /// What is asked, where, and what goes out ([`parts`]), with the box each is drawn in.
        asked: (Vec<u16>, RECT),
        at: (Vec<u16>, RECT),
        out: (Vec<u16>, RECT),
        /// The card `out` sits on.
        card: RECT,
        /// Where the question's ground ends and the buttons' begins; the box's size.
        split: i32,
        size: (i32, i32),
        wait_ms: u32,
        /// Windows rounds the corners and draws the edge (Windows 11): else the box draws it.
        round: bool,
    }

    /// A question as the box lays it out (pure): what is asked (its first paragraph), where
    /// (its second), and the rest: what is about to go out, or what a yes allows.
    pub(super) fn parts(text: &str) -> (&str, &str, &str) {
        let mut p = text.splitn(3, "\n\n").map(str::trim);
        (
            p.next().unwrap_or(""),
            p.next().unwrap_or(""),
            p.next().unwrap_or(""),
        )
    }

    /// `0xRRGGBB` as GDI takes a colour (pure).
    fn rgb(c: u32) -> COLORREF {
        COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
    }

    /// `a` over `b`, `part` of 256 of it `a` (pure).
    pub(super) fn mix(a: u32, b: u32, part: u32) -> u32 {
        let ch = |s: u32| (((a >> s) & 0xFF) * part + ((b >> s) & 0xFF) * (256 - part)) / 256;
        (ch(16) << 16) | (ch(8) << 8) | ch(0)
    }

    /// Whether black words read better on `c` than white ones (pure).
    pub(super) fn bright(c: u32) -> bool {
        ((c >> 16) & 0xFF) * 299 + ((c >> 8) & 0xFF) * 587 + (c & 0xFF) * 114 > 150_000
    }

    /// A value of the owner's under `HKEY_CURRENT_USER`, read into `out`: how many bytes.
    fn setting(
        key: PCWSTR,
        name: PCWSTR,
        kind: REG_ROUTINE_FLAGS,
        out: &mut [u8],
    ) -> Option<usize> {
        let mut n = out.len() as u32;
        // SAFETY: an out buffer with its length; both strings are literals.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                kind,
                None,
                Some(out.as_mut_ptr().cast()),
                Some(&mut n),
            )
        };
        (r.0 == 0).then_some(n as usize)
    }

    /// The owner's theme and accent colour as Windows keeps them: the dark look and Windows'
    /// own blue where it keeps none.
    fn look() -> Look {
        let mut four = [0u8; 4];
        let light = setting(
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            &mut four,
        ) == Some(4)
            && four != [0; 4];
        #[cfg(test)]
        let light = TEST_FACE.with(Cell::get).map_or(light, |(l, _)| l);
        let mut look = if light { LIGHT } else { DARK };
        // the accent's eight shades, light to dark, four bytes each (red, green, blue, a spare):
        // Windows draws a dialog's main button in the second on dark, the fifth on light
        let mut shades = [0u8; 32];
        if setting(
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            &mut shades,
        ) == Some(32)
        {
            let at = if light { 16 } else { 4 };
            look.accent = ((shades[at] as u32) << 16)
                | ((shades[at + 1] as u32) << 8)
                | shades[at + 2] as u32;
            look.on_accent = if bright(look.accent) {
                0x000000
            } else {
                0xFFFFFF
            };
        }
        look
    }

    /// A font of Windows 11's own dialogs (`face`, `size` px, `weight` 400 or 600), or Segoe UI
    /// on a PC that has no such face.
    fn font(dc: HDC, face: &str, size: i32, weight: i32) -> HFONT {
        let make = |face: &str| {
            let mut lf = LOGFONTW {
                lfHeight: -size,
                lfWeight: weight,
                lfQuality: CLEARTYPE_QUALITY,
                ..Default::default()
            };
            for (to, from) in lf.lfFaceName.iter_mut().zip(face.encode_utf16().take(31)) {
                *to = from;
            }
            // SAFETY: a font from a structure of this function's own.
            unsafe { CreateFontIndirectW(&lf) }
        };
        let f = make(face);
        let mut got = [0u16; 64];
        // SAFETY: the font is selected, asked its real face, and the old one put back.
        unsafe {
            let old = SelectObject(dc, f.into());
            GetTextFaceW(dc, Some(&mut got));
            SelectObject(dc, old);
        }
        if String::from_utf16_lossy(&got).trim_end_matches('\0') == face {
            return f;
        }
        // SAFETY: the font made above, selected nowhere.
        let _ = unsafe { DeleteObject(f.into()) };
        make("Segoe UI")
    }

    /// How text wraps in the box: at words, a word longer than a line (an address, a path) at
    /// its letters, and `&` is a letter.
    const WRAP: DRAW_TEXT_FORMAT =
        DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_EDITCONTROL.0 | DT_NOPREFIX.0);

    /// How tall `text` stands in `font` at `width` (0 for no text).
    fn tall(dc: HDC, font: HFONT, text: &[u16], width: i32) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let mut r = RECT {
            right: width,
            ..Default::default()
        };
        let mut t = text.to_vec();
        // SAFETY: measures a copy of the text in the font; the old font is put back.
        unsafe {
            let old = SelectObject(dc, font.into());
            DrawTextW(dc, &mut t, &mut r, WRAP | DT_CALCRECT);
            SelectObject(dc, old);
        }
        r.bottom
    }

    /// `text` on `dc` in `font` and the colour `ink`, in `r`.
    fn words(dc: HDC, font: HFONT, ink: u32, text: &[u16], mut r: RECT, how: DRAW_TEXT_FORMAT) {
        if text.is_empty() {
            return;
        }
        let mut t = text.to_vec();
        // SAFETY: draws a copy of the text; the old font is put back.
        unsafe {
            let old = SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, rgb(ink));
            DrawTextW(dc, &mut t, &mut r, how);
            SelectObject(dc, old);
        }
    }

    /// `r` of `dc` in one colour.
    fn fill(dc: HDC, r: RECT, colour: u32) {
        // SAFETY: a brush made and freed here.
        unsafe {
            let b = CreateSolidBrush(rgb(colour));
            FillRect(dc, &r, b);
            let _ = DeleteObject(b.into());
        }
    }

    /// A box with round corners on `dc`: `fill` inside a one-pixel `edge`, on `ground`. Drawn at
    /// four times its size and shrunk, which smooths the corners (GDI's own are stepped).
    fn rounded(dc: HDC, r: RECT, radius: i32, fill_: u32, edge: u32, ground: u32) {
        const BIG: i32 = 4;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        // SAFETY: a picture in memory, drawn, copied to `dc` and freed here.
        unsafe {
            let mem = CreateCompatibleDC(Some(dc));
            let bmp = CreateCompatibleBitmap(dc, w * BIG, h * BIG);
            let old_bmp = SelectObject(mem, bmp.into());
            fill(
                mem,
                RECT {
                    left: 0,
                    top: 0,
                    right: w * BIG,
                    bottom: h * BIG,
                },
                ground,
            );
            let pen = CreatePen(PS_INSIDEFRAME, BIG, rgb(edge));
            let brush = CreateSolidBrush(rgb(fill_));
            let (old_pen, old_brush) = (
                SelectObject(mem, pen.into()),
                SelectObject(mem, brush.into()),
            );
            let _ = RoundRect(
                mem,
                0,
                0,
                w * BIG,
                h * BIG,
                radius * 2 * BIG,
                radius * 2 * BIG,
            );
            SetStretchBltMode(dc, HALFTONE);
            let _ = SetBrushOrgEx(dc, 0, 0, None);
            let _ = StretchBlt(
                dc,
                r.left,
                r.top,
                w,
                h,
                Some(mem),
                0,
                0,
                w * BIG,
                h * BIG,
                SRCCOPY,
            );
            SelectObject(mem, old_pen);
            SelectObject(mem, old_brush);
            SelectObject(mem, old_bmp);
            let _ = DeleteObject(pen.into());
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
        }
    }

    /// How long the box still waits, as its clock says it (pure): whole seconds, rounded up.
    pub(super) fn clock(wait_ms: u32, gone_ms: u64) -> String {
        let left = (wait_ms as u64).saturating_sub(gone_ms).div_ceil(1000);
        format!("Closes in {left} s")
    }

    /// The strip of the box its name and clock are on, in the box's own pixels.
    fn head(dpi: i32, width: i32) -> RECT {
        RECT {
            left: PAD * dpi / 96,
            top: 16 * dpi / 96,
            right: width - PAD * dpi / 96,
            bottom: 38 * dpi / 96,
        }
    }

    /// The box's face: its name and the time left, the question, where it is asked about, what
    /// is about to go out on a card, and the buttons' ground under a line. Drawn in memory and
    /// shown in one copy, so a second of the clock never flickers.
    fn paint(h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: this thread's own window, between its BeginPaint and EndPaint.
        unsafe {
            let screen = BeginPaint(h, &mut ps);
            draw(screen);
            let _ = EndPaint(h, &ps);
        }
    }

    /// [`paint`] onto `screen`: the window's own DC, or one Windows hands it to be printed on.
    fn draw(screen: HDC) {
        FACE.with(|f| {
            let f = f.borrow();
            if let Some(s) = f.as_ref() {
                let (w, hh) = s.size;
                let one = (s.dpi / 96).max(1);
                // SAFETY: a picture in memory of the window's size, freed below.
                let (dc, bmp, old) = unsafe {
                    let dc = CreateCompatibleDC(Some(screen));
                    let bmp = CreateCompatibleBitmap(screen, w, hh);
                    (dc, bmp, SelectObject(dc, bmp.into()))
                };
                let at = |l, t, r, b| RECT {
                    left: l,
                    top: t,
                    right: r,
                    bottom: b,
                };
                fill(dc, at(0, 0, w, s.split), s.look.top);
                fill(dc, at(0, s.split, w, hh), s.look.bottom);
                fill(dc, at(0, s.split, w, s.split + one), s.look.line);
                let strip = head(s.dpi, w);
                let name: Vec<u16> = "Clippy".encode_utf16().collect();
                let one_line = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
                words(dc, s.small, s.look.soft, &name, strip, one_line);
                // SAFETY: a clock read.
                let gone = unsafe { GetTickCount64() }.saturating_sub(SHOWN.with(Cell::get));
                let left: Vec<u16> = clock(s.wait_ms, gone).encode_utf16().collect();
                words(dc, s.small, s.look.faint, &left, strip, one_line | DT_RIGHT);
                words(dc, s.title, s.look.text, &s.asked.0, s.asked.1, WRAP);
                words(dc, s.body, s.look.soft, &s.at.0, s.at.1, WRAP);
                if !s.out.0.is_empty() {
                    let r = 6 * s.dpi / 96;
                    rounded(dc, s.card, r, s.look.card, s.look.card_edge, s.look.top);
                    words(dc, s.body, s.look.text, &s.out.0, s.out.1, WRAP);
                }
                // SAFETY: the picture goes to the window and is freed.
                unsafe {
                    if !s.round {
                        let b = CreateSolidBrush(rgb(s.look.edge));
                        FrameRect(dc, &at(0, 0, w, hh), b);
                        let _ = DeleteObject(b.into());
                    }
                    let _ = BitBlt(screen, 0, 0, w, hh, Some(dc), 0, 0, SRCCOPY);
                    SelectObject(dc, old);
                    let _ = DeleteObject(bmp.into());
                    let _ = DeleteDC(dc);
                }
            }
        });
    }

    /// What Windows hands the box to draw one of its buttons with (`DRAWITEMSTRUCT`, as
    /// `winuser.h` lays it out).
    #[repr(C)]
    struct DrawItem {
        kind: u32,
        id: u32,
        item: u32,
        action: u32,
        state: u32,
        window: HWND,
        dc: HDC,
        rc: RECT,
        data: usize,
    }

    /// A button's face: Yes filled with the owner's accent colour, No plain; each a shade off
    /// under the pointer and another while held down.
    fn draw_button(d: &DrawItem) {
        FACE.with(|f| {
            let f = f.borrow();
            let Some(s) = f.as_ref() else {
                return;
            };
            let id = d.id as i32;
            let (down, hot) = (d.state & 1 != 0, HOT.with(Cell::get) == id); // ODS_SELECTED
            let l = &s.look;
            let (face, edge, ink, word) = if id == IDYES {
                let part = if down {
                    204
                } else if hot {
                    230
                } else {
                    256
                };
                let c = mix(l.accent, l.bottom, part);
                (c, c, l.on_accent, "Yes")
            } else {
                let c = if down {
                    mix(l.plain, l.bottom, 128)
                } else if hot {
                    l.plain_hot
                } else {
                    l.plain
                };
                (c, l.plain_edge, l.text, "No")
            };
            rounded(d.dc, d.rc, 4 * s.dpi / 96, face, edge, l.bottom);
            let word: Vec<u16> = word.encode_utf16().collect();
            let middle = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
            words(d.dc, s.body, ink, &word, d.rc, middle);
        });
    }

    /// The pointer came over button `id`: it is drawn so until the pointer leaves it.
    fn hot(h: HWND, id: i32) {
        if HOT.with(|x| x.replace(id)) != id {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            // SAFETY: this thread's own button.
            unsafe {
                let _ = TrackMouseEvent(&mut t);
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }

    /// The pointer left button `id`.
    fn cool(h: HWND, id: i32) {
        if HOT.with(Cell::get) == id {
            HOT.with(|x| x.set(0));
        }
        // SAFETY: this thread's own button.
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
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
            WM_MOUSEMOVE => hot(h, IDYES),
            WM_MOUSELEAVE => cool(h, IDYES),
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

    /// The No button, drawn as under the pointer while it is. Every press is the button's own.
    unsafe extern "system" fn no_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_MOUSEMOVE => hot(h, IDNO),
            WM_MOUSELEAVE => cool(h, IDNO),
            _ => {}
        }
        let old = NO_PROC.with(Cell::get);
        // SAFETY: the button's own procedure, saved when it was subclassed.
        unsafe { CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(old), h, m, wp, lp) }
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
            // the box paints all of itself: nothing is erased first
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                paint(h);
                return LRESULT(0);
            }
            WM_PRINTCLIENT => {
                draw(HDC(wp.0 as *mut _));
                return LRESULT(0);
            }
            WM_DRAWITEM => {
                // SAFETY: Windows passes a button's drawing as this structure, alive for the
                // length of the message.
                if let Some(d) = unsafe { (lp.0 as *const DrawItem).as_ref() } {
                    draw_button(d);
                }
                return LRESULT(1);
            }
            // it has no title bar: the owner moves it by any part that is not a button
            WM_NCHITTEST => return LRESULT(HTCAPTION as isize),
            WM_TIMER if wp.0 == TIMER_CLOCK => {
                let strip = FACE.with(|f| f.borrow().as_ref().map(|s| head(s.dpi, s.size.0)));
                // SAFETY: this thread's own window; the rectangle outlives the call.
                let _ = unsafe {
                    InvalidateRect(Some(h), strip.as_ref().map(|r| r as *const RECT), false)
                };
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
    ///
    /// It looks as Windows 11's own dialogs do, in the owner's theme ([`look`]): its name and
    /// the time left, the question large, where it is asked about under it, what is about to
    /// go out on a card ([`parts`]), and the two buttons on their own ground ([`paint`],
    /// [`draw_button`]).
    pub(super) fn ask_box(text: &str, wait_ms: u32, arm_ms: u64, shown: &dyn Fn(HWND)) -> i32 {
        ANSWER.with(|a| a.set(IDNO));
        ARM.with(|a| a.set(arm_ms));
        PRESSED.with(|p| p.set(false));
        HOT.with(|h| h.set(0));
        // SAFETY: a window, its children and a message loop owned by this thread; every
        // string outlives the call it is passed to.
        unsafe {
            let Ok(inst) = GetModuleHandleW(None) else {
                return IDNO;
            };
            let wc = WNDCLASSW {
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(proc_),
                hInstance: inst.into(),
                lpszClassName: w!("ClippyAsk"),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let dpi = (GetDpiForSystem() as i32).max(96);
            #[cfg(test)]
            let dpi = TEST_FACE.with(Cell::get).map_or(dpi, |(_, d)| d);
            let px = |v: i32| v * dpi / 96;
            let (style, ex) = (
                WS_POPUP | WS_CLIPCHILDREN,
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            );
            // the box grows to hold its question, the card never past 300 units: what goes out
            // comes already cut to its start and end ([`super::post_question`])
            let (asked, at, out) = parts(text);
            let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
            let (asked, at, out) = (wide(asked), wide(at), wide(out));
            let dc = GetDC(None);
            let title = font(dc, "Segoe UI Variable Display", px(20), 600);
            let body = font(dc, "Segoe UI Variable Text", px(14), 400);
            let small = font(dc, "Segoe UI Variable Small", px(12), 400);
            let fonts = [title, body, small];
            let free = |fonts: [HFONT; 3]| {
                for f in fonts {
                    let _ = DeleteObject(f.into());
                }
            };
            let (left, inner) = (px(PAD), px(WIDTH - 2 * PAD));
            let mut y = px(50);
            let asked_r = RECT {
                left,
                top: y,
                right: left + inner,
                bottom: y + tall(dc, title, &asked, inner),
            };
            y = asked_r.bottom;
            let at_h = tall(dc, body, &at, inner).min(px(120));
            if at_h > 0 {
                y += px(6);
            }
            let at_r = RECT {
                left,
                top: y,
                right: left + inner,
                bottom: y + at_h,
            };
            y = at_r.bottom;
            let out_h = tall(dc, body, &out, inner - px(28)).min(px(300));
            let (mut card, mut out_r) = (RECT::default(), RECT::default());
            if out_h > 0 {
                y += px(16);
                card = RECT {
                    left,
                    top: y,
                    right: left + inner,
                    bottom: y + out_h + px(24),
                };
                out_r = RECT {
                    left: card.left + px(14),
                    top: card.top + px(12),
                    right: card.right - px(14),
                    bottom: card.bottom - px(12),
                };
                y = card.bottom;
            }
            ReleaseDC(None, dc);
            let split = y + px(PAD);
            let (w, h) = (px(WIDTH), split + px(PAD + 32 + PAD));
            // the middle of the screen the pointer is on
            let mut pointer = POINT::default();
            let _ = GetCursorPos(&mut pointer);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromPoint(pointer, MONITOR_DEFAULTTOPRIMARY), &mut mi);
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
                free(fonts);
                return IDNO;
            };
            // Windows 11 rounds the corners and draws the edge and the shadow; an older
            // Windows refuses, and the box draws a square edge of its own
            let look = look();
            let round = DwmSetWindowAttribute(
                main,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&DWMWCP_ROUND).cast(),
                4,
            )
            .is_ok();
            if round {
                let edge = rgb(look.edge);
                let _ = DwmSetWindowAttribute(
                    main,
                    DWMWA_BORDER_COLOR,
                    std::ptr::from_ref(&edge).cast(),
                    4,
                );
            }
            FACE.with(|f| {
                *f.borrow_mut() = Some(Face {
                    look,
                    dpi,
                    title,
                    body,
                    small,
                    asked: (asked, asked_r),
                    at: (at, at_r),
                    out: (out, out_r),
                    card,
                    split,
                    size: (w, h),
                    wait_ms,
                    round,
                })
            });
            // Yes and No share the width, as the buttons of Windows' own dialogs do
            let button_w = (inner - px(8)) / 2;
            let button = |text: PCWSTR, x: i32, id: i32| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Button"),
                    text,
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_OWNERDRAW as u32),
                    x,
                    split + px(PAD),
                    button_w,
                    px(32),
                    Some(main),
                    Some(HMENU(id as usize as *mut _)),
                    Some(inst.into()),
                    None,
                )
                .ok()
            };
            let yes = button(w!("Yes"), left, IDYES);
            let no = button(w!("No"), left + inner - button_w, IDNO);
            let Some(yes) = yes else {
                let _ = DestroyWindow(main);
                FACE.with(|f| *f.borrow_mut() = None);
                free(fonts);
                return IDNO;
            };
            YES_PROC.with(|p| p.set(GetWindowLongPtrW(yes, GWLP_WNDPROC)));
            SetWindowLongPtrW(yes, GWLP_WNDPROC, yes_proc as *const () as isize);
            if let Some(no) = no {
                NO_PROC.with(|p| p.set(GetWindowLongPtrW(no, GWLP_WNDPROC)));
                SetWindowLongPtrW(no, GWLP_WNDPROC, no_proc as *const () as isize);
            }
            SHOWN.with(|s| s.set(GetTickCount64()));
            SetTimer(Some(main), TIMER_END, wait_ms, None);
            SetTimer(Some(main), TIMER_CLOCK, 1000, None);
            let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
            shown(main);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            FACE.with(|f| *f.borrow_mut() = None);
            free(fonts);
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
        // (and the shared browser's keyboard is let go meanwhile: other agents work on)
        let answer = crate::share::aside(|| {
            std::thread::spawn(move || {
                if crate::desktop::thread_desktop()
                    .is_none_or(|d| !d.eq_ignore_ascii_case("Default"))
                {
                    return None;
                }
                Some(ask_box(&text, WAIT_MS, ARM_MS, &|_| {}))
            })
            .join()
            .ok()
            .flatten()
        });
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
        mail: &[String],
    ) -> Result<(), String> {
        if !crate::desktop::asks(crate::desktop::Ask::Post) {
            return Ok(());
        }
        const LEFT: &str = "Nothing was posted: leave the draft for the owner and tell them";
        let key = super::post_key(host, button);
        held(&key, LEFT)?;
        let a = ask(&super::post_question(button, title, host, outgoing, mail));
        remember(&a, &key);
        answered(
            a,
            &format!("{button:?}"),
            "posts as the owner",
            LEFT,
            format!(
                "The owner said no to {button:?}. {LEFT}. Do not post it another way or try again"
            ),
        )
    }

    /// Ask the owner whether Enter may send what the box holds on a chat site
    /// ([`super::send_question`]): as [`owner_posts`], under the same switch.
    pub fn owner_sends(title: &str, host: Option<&str>, outgoing: &str) -> Result<(), String> {
        if !crate::desktop::asks(crate::desktop::Ask::Post) {
            return Ok(());
        }
        const LEFT: &str = "Nothing was sent: leave the message for the owner and tell them";
        let key = super::post_key(host, "enter");
        held(&key, LEFT)?;
        let a = ask(&super::send_question(title, host, outgoing));
        remember(&a, &key);
        answered(
            a,
            "Enter",
            "sends a message as the owner",
            LEFT,
            format!("The owner said no. {LEFT}. Do not send it another way or try again"),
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
        let paths: Vec<String> = files
            .iter()
            .map(|f| format!("{}\\{}", f.folder, f.name))
            .collect();
        let key = super::upload_key(host, &paths);
        held(&key, LEFT)?;
        let what = match files {
            [one] => format!("Uploading {:?}", one.name),
            many => format!("Uploading {} files", many.len()),
        };
        let a = ask(&super::upload_question(files, host));
        remember(&a, &key);
        answered(
            a,
            &what,
            "sends the owner's files off this PC",
            LEFT,
            format!("The owner said no. {LEFT}. Do not send it another way"),
        )
    }

    /// The same question the owner said no to in the last five minutes is not asked again.
    fn held(key: &str, left: &str) -> Result<(), String> {
        match super::said_no(key, std::time::Instant::now()) {
            Some(ago) => Err(format!(
                "asked {} ago: the owner said no. {left}",
                super::ago_text(ago)
            )),
            None => Ok(()),
        }
    }

    /// A No, or no answer, is remembered for [`held`].
    fn remember(a: &Answer, key: &str) {
        let no = match a {
            Answer::No | Answer::Late => true,
            #[cfg(test)]
            Answer::Test(_) => TEST_REMEMBERS.with(std::cell::Cell::get),
            _ => false,
        };
        if no {
            super::remember_no(key, std::time::Instant::now());
        }
    }

    #[cfg(test)]
    thread_local! {
        /// A test of the hold sets this: its test answers count as a No.
        pub static TEST_REMEMBERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    fn a_key_that_brings_another_window_forward_only_ends_a_list() {
        for k in [
            "alt+tab",
            "Alt+Shift+Tab",
            "ctrl+alt+tab",
            "alt+esc",
            "ctrl+esc",
            "alt+f4",
            "win",
            "win+1",
            "LWin+d",
            "windows+tab",
        ] {
            assert!(switches_window(k), "{k}");
        }
        for k in [
            "tab",
            "shift+tab",
            "ctrl+tab",
            "esc",
            "enter",
            "alt+d",
            "ctrl+f4",
            "f4",
        ] {
            assert!(!switches_window(k), "{k}");
        }
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            switch_before_end(&l(&["alt+tab", "enter"])),
            Some("alt+tab")
        );
        assert_eq!(
            switch_before_end(&l(&["ctrl+a", "win+2", "x"])),
            Some("win+2")
        );
        assert_eq!(switch_before_end(&l(&["ctrl+a", "alt+tab"])), None);
        assert_eq!(switch_before_end(&l(&["alt+tab"])), None);
        assert_eq!(switch_before_end(&l(&[])), None);
    }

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
            "win+alt+b",
        ] {
            assert_eq!(access_key_letter(no), None, "{no}");
        }
        // multi-key combos press all non-modifier keys while Alt is held
        assert_eq!(access_key_letter("alt+shift+k+capslock"), Some('k'));
        assert_eq!(access_key_letters("alt+b+c"), vec!['b', 'c']);
        assert_eq!(access_key_letter("alt+b+c"), Some('b'));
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
            ("Schedule", "Hyperlink", Some("www.espn.com")),
            ("Poster", "Button", Some("shop.example.com")),
            ("Post", "Text", Some("x.com")),
            ("Post", "TabItem", Some("x.com")),
            ("Post", "Edit", Some("x.com")),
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
            assert!(
                browser_file_picker("#32770", Some(exe), None, false),
                "{exe}"
            );
        }
        // fail closed: a browser's dialog still building (no box yet), and one whose process
        // can't be read while a browser's window owns it, are the picker until they show the
        // Save box
        for (exe, owner) in [(Some("msedge.exe"), None), (None, Some("chrome.exe"))] {
            assert!(
                browser_file_picker("#32770", exe, owner, false),
                "{exe:?} {owner:?}"
            );
        }
        for (class, exe, owner, save) in [
            ("#32770", Some("msedge.exe"), None, true),   // Save As
            ("#32770", Some("notepad.exe"), None, false), // another app's Open
            ("#32770", Some("notepad.exe"), Some("msedge.exe"), false), // read: its own
            ("#32770", None, None, false),                // nothing to go by
            ("#32770", None, Some("notepad.exe"), false), // another app's dialog
            ("#32770", None, Some("msedge.exe"), true),   // a browser's Save As
            ("Chrome_WidgetWin_1", Some("msedge.exe"), None, false),
        ] {
            assert!(
                !browser_file_picker(class, exe, owner, save),
                "{class} {exe:?} {owner:?} {save}"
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
                "Hello\u{202E} world \n\n second line",
                &[]
            ),
            "Post this as you on x.com?\n\n\"Post\" - Home / X\n\n\"Hello world second line\""
        );
        assert_eq!(
            post_question("Send", "", None, "", &[]),
            "Post this as you?\n\n\"Send\""
        );
        // under 240 characters: all of it
        let short = "a".repeat(240);
        let q = post_question("Post", "Home / X", Some("x.com"), &short, &[]);
        assert!(q.ends_with(&format!("\"{short}\"")), "{q}");
        // longer: its first 150 and last 80, and how long it is
        let long = format!("{}{}{}", "h".repeat(150), "m".repeat(1610), "t".repeat(80));
        let q = post_question("Post", "Home / X", Some("x.com"), &long, &[]);
        let shown = q.rsplit("\n\n").next().unwrap();
        assert_eq!(
            shown,
            format!(
                "\"{}\u{2026}{}\" (1,840 characters)",
                "h".repeat(150),
                "t".repeat(80)
            )
        );
        // a mail: its To and Subject above its text
        let q = post_question(
            "Send",
            "Inbox - Outlook",
            Some("outlook.live.com"),
            "See you at 6",
            &["To: pat@example.com".into(), "Subject: Dinner".into()],
        );
        assert!(
            q.ends_with("\n\nTo: pat@example.com\nSubject: Dinner\n\"See you at 6\""),
            "{q}"
        );
        // Enter on a chat site
        assert_eq!(
            send_question(
                "General | Discord - Microsoft Edge",
                Some("discord.com"),
                "hi all"
            ),
            "Send this as you on discord.com?\n\nGeneral | Discord\n\n\"hi all\""
        );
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
        assert_eq!(
            owner_posts("Post", "Home / X", Some("x.com"), "hi", &[]),
            Ok(())
        );
        let e = owner_uploads(&photo, Some("x.com")).unwrap_err();
        assert!(e.contains("Upload this file to x.com?"), "{e}");
        set(r#"{"ask_post": true, "ask_upload": false, "ask_spend": false}"#);
        let e = owner_posts("Post", "Home / X", Some("x.com"), "hi", &[]).unwrap_err();
        assert!(e.contains("Post this as you on x.com?"), "{e}");
        assert_eq!(owner_uploads(&photo, Some("x.com")), Ok(()));
        // no setting turns the spend question off
        let e = owner_yes("Buy now", "Cart", Some("shop.example.com")).unwrap_err();
        assert!(e.contains("asked (test)"), "{e}");
        set("{}");
        assert!(owner_posts("Post", "", None, "", &[]).is_err());
        TEST_SETTINGS.with(|s| *s.borrow_mut() = None);
        assert_eq!(ASKED.with(|a| a.borrow().len()), 4);
    }

    /// The keys clippy never sends: one that closes the owner's lent browser or a tab of it
    /// (any spelling), one that opens a browser's developer tools; Paste is told apart, and
    /// Shift+Enter from Enter.
    #[test]
    fn keys_that_close_a_lent_browser_open_devtools_or_paste_are_known_in_any_spelling() {
        use crate::private::Family::{Chromium as C, Gecko as G};
        for k in [
            "ctrl+w",
            "Ctrl+W",
            "control+w",
            "ctrl+shift+w",
            "shift+ctrl+W",
            "ctrl+f4",
            "alt+f4",
            "Alt+F4",
            "ctrl+shift+t",
            "ctrl+q",
            "lctrl+w",
            "ctrl+shift+q",
        ] {
            assert!(closes_browser_key(k, C), "{k}");
            assert!(closes_browser_key(k, G), "{k}");
        }
        for k in ["w", "ctrl+t", "f4", "ctrl+tab", "alt+w", "ctrl+alt+w"] {
            assert!(!closes_browser_key(k, C), "{k}");
            assert!(!closes_browser_key(k, G), "{k}");
        }
        // each family's own: Opera's Exit; Firefox's Undo Close Window (Chromium: a new
        // InPrivate / Incognito window)
        assert!(closes_browser_key("ctrl+shift+x", C) && !closes_browser_key("ctrl+shift+x", G));
        assert!(closes_browser_key("Ctrl+Shift+N", G) && !closes_browser_key("ctrl+shift+n", C));
        for k in ["f12", "F12", "ctrl+shift+i", "Ctrl+Shift+J", "shift+ctrl+c"] {
            assert!(opens_devtools_key(k, C), "{k}");
            assert!(opens_devtools_key(k, G), "{k}");
        }
        for k in ["ctrl+i", "ctrl+c", "f11", "i"] {
            assert!(!opens_devtools_key(k, C), "{k}");
            assert!(!opens_devtools_key(k, G), "{k}");
        }
        // Firefox's own: console, network, responsive design, debugger, browser toolbox, panes
        for k in [
            "ctrl+shift+k",
            "Ctrl+Shift+E",
            "ctrl+shift+m",
            "ctrl+shift+z",
            "ctrl+alt+shift+i",
            "shift+alt+ctrl+I",
            "shift+f7",
            "shift+f5",
            "shift+f9",
        ] {
            assert!(opens_devtools_key(k, G), "{k}");
            assert!(!opens_devtools_key(k, C), "{k}");
        }
        for k in ["ctrl+v", "Ctrl+V", "shift+insert", "ctrl+shift+v"] {
            assert!(pastes_key(k), "{k}");
        }
        for k in ["v", "ctrl+c", "insert", "alt+v"] {
            assert!(!pastes_key(k), "{k}");
        }
        assert!(with_shift("shift+enter") && with_shift("Shift+Return"));
        assert!(!with_shift("enter") && !with_shift("ctrl+enter"));
        // multi-key combos with extra non-modifier keys must still be caught
        assert!(opens_devtools_key("f12+capslock", C));
        assert!(opens_devtools_key("ctrl+shift+i+capslock", C));
        assert!(opens_devtools_key("capslock+f12", G));
        assert!(closes_browser_key("ctrl+w+capslock", C));
        assert!(closes_browser_key("alt+f4+capslock", G));
        assert!(pastes_key("ctrl+v+capslock"));
        assert!(pastes_key("shift+insert+capslock"));
        // address bar shortcuts (including multi-key variants)
        for k in [
            "ctrl+l",
            "Ctrl+L",
            "alt+d",
            "f6",
            "shift+f6",
            "ctrl+l+capslock",
            "alt+d+capslock",
            "f6+capslock",
        ] {
            assert!(focuses_address_bar_key(k), "{k}");
        }
        for k in ["l", "d", "ctrl+d", "alt+l", "f5"] {
            assert!(!focuses_address_bar_key(k), "{k}");
        }
    }

    /// A browser's own pages (settings, passwords, extensions) are known in every browser's
    /// spelling; a web page, a file and about:blank are pages; Firefox's and Vivaldi's own
    /// window documents are the browser's interface.
    #[test]
    fn a_browsers_own_pages_are_known_in_every_browser() {
        for u in [
            "about:logins",
            "about:preferences#privacy",
            "about:addons",
            "About:Config",
            "about:newtab",
            "chrome://settings/passwords",
            "chrome://password-manager/passwords",
            "edge://wallet/passwords",
            "edge://settings/profiles",
            "brave://settings",
            "vivaldi://settings/all",
            "opera://settings",
            "chrome-extension://abcdefghijklmnop/popup.html",
            "moz-extension://1234-5678/options.html",
            "view-source:chrome://settings",
            "https://passwords.google.com/",
            "https://passwords.google.com/options?ep=1",
            "https://passwords.google.com:443/",
            "https://passwords.google.com./",
            "https://passwords.google.com.:443/options",
            "https://user@passwords.google.com/",
            "https://user:pass@passwords.google.com:443/",
            "https://passwords.google.:443/",
            "devtools://devtools/x",
        ] {
            assert!(browser_page(u), "{u}");
        }
        for u in [
            "about:blank",
            "about:blank#x",
            "https://example.com/about:logins",
            "https://www.google.com/search?q=chrome://settings",
            "http://127.0.0.1:8000/index.html",
            "file:///C:/x/y.html",
            "view-source:https://example.com/",
            "https://passwords.google.com.evil.example/",
            "https://passwords.google.com@evil.example/",
            "",
        ] {
            assert!(!browser_page(u), "{u}");
        }
        for u in [
            "chrome://browser/content/browser.xhtml",
            "CHROME://browser/content/browser.xhtml",
            "chrome-extension://mpognobbkildjkofajifpdfhcoklimli/browser.html",
        ] {
            assert!(browser_ui_doc(u), "{u}");
        }
        for u in ["chrome://settings/", "https://example.com/", "about:blank"] {
            assert!(!browser_ui_doc(u), "{u}");
        }
    }

    /// F1: the page a Firefox window shows is the largest Document that is not its own
    /// interface, whatever its address. As built the page was the largest WEB Document, so
    /// about:logins read as "" (or as a web frame inside about:addons) and the lent browser's
    /// wall let it through.
    #[test]
    fn firefox_at_its_own_page_shows_that_page() {
        let w = |v: &str, a: i64| (v.to_string(), a);
        let logins = [
            w("chrome://browser/content/browser.xhtml", 1_000_000),
            w("about:logins", 600_000),
        ];
        assert_eq!(shown_page(&logins).as_deref(), Some("about:logins"));
        assert!(browser_page(&shown_page(&logins).unwrap()));
        assert_eq!(page_address(&logins), None, "the web-only reading");
        let addons = [
            w("chrome://browser/content/browser.xhtml", 1_000_000),
            w("about:addons", 600_000),
            w("https://discovery.addons.mozilla.org/", 200_000),
        ];
        assert_eq!(shown_page(&addons).as_deref(), Some("about:addons"));
        let web = [
            w("chrome://browser/content/browser.xhtml", 1_000_000),
            w("chrome://devtools/content/framework/toolbox.xhtml", 900_000),
            w("https://example.com/", 600_000),
            w("https://ads.example/frame", 1000),
        ];
        assert_eq!(shown_page(&web).as_deref(), Some("https://example.com/"));
        assert_eq!(
            shown_page(&[w("chrome://browser/content/browser.xhtml", 9)]),
            None
        );
        assert_eq!(shown_page(&[w("about:logins", 0)]), None, "not drawn");
    }

    /// R1: a window of the lent browser that has a page area but gives no address (a popup
    /// whose page isn't found, an address bar not found, a tree not built yet) counts as at
    /// its own page: as built it counted as a web page and the browser stayed lent. A window
    /// with no page area (a menu, a tooltip) doesn't. R2: its new-tab or start page leaves the
    /// browser lent.
    #[test]
    fn a_lent_window_that_cant_be_told_walls_and_a_new_tab_doesnt() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(lent_window_walls(&[], true), "can't tell: walled");
        assert!(!lent_window_walls(&[], false), "a menu");
        assert!(!lent_window_walls(&s(&["https://shop.example/"]), true));
        assert!(!lent_window_walls(&s(&["https://a.b/", "a.b"]), true));
        assert!(
            lent_window_walls(&s(&["https://a.b/", "chrome://settings"]), true),
            "on its way"
        );
        assert!(lent_window_walls(&s(&["about:logins"]), true));
        for u in [
            "chrome://newtab/",
            "chrome://new-tab-page/",
            "chrome://new-tab-page-third-party/",
            // Chrome's new-tab page's own frames, as its window gives them
            "chrome-untrusted://new-tab-page/one-google-bar?paramsencoded=",
            "edge://newtab/",
            "about:newtab",
            "about:home",
            "about:blank",
            "about:privatebrowsing",
            "brave://newtab/",
            "vivaldi://startpage",
            "opera://startpage/",
        ] {
            assert!(start_page(u) && !walls_lent_browser(u), "{u}");
            assert!(!lent_window_walls(&s(&[u]), true), "{u}");
        }
        for u in [
            "chrome://settings/",
            "chrome://password-manager/passwords",
            "edge://wallet",
            "about:preferences",
            "chrome://newtab-evil",
            "chrome://history/?q=newtab",
            "chrome://settings/newtab",
            "chrome-untrusted://print/1",
        ] {
            assert!(!start_page(u) && walls_lent_browser(u), "{u}");
        }
    }

    /// F2: the lent browser's frame items that lead to its own pages are known by name; a
    /// page's link of the same name, and Edge's menu button, are not.
    #[test]
    fn the_frame_items_to_a_browsers_own_pages_are_known() {
        for (n, k) in [
            ("Settings", "MenuItem"),
            ("Passwords", "MenuItem"),
            ("Passwords and autofill", "MenuItem"),
            ("Google Password Manager", "MenuItem"),
            ("Extensions", "MenuItem"),
            ("Manage Extensions", "MenuItem"),
            ("Add-ons and themes", "MenuItem"),
            ("History", "MenuItem"),
            ("History (Ctrl+H)", "Button"),
            ("History\tCtrl+H", "MenuItem"),
            ("Downloads", "Button"),
            ("Bookmark manager", "MenuItem"),
            ("Wallet", "Button"),
            ("Delete browsing data", "MenuItem"),
        ] {
            assert!(opens_browser_page_item(n, k), "{n}");
        }
        for (n, k) in [
            ("Settings and more (Alt+F)", "Button"),
            ("Settings", "Text"),
            ("History of Rome", "MenuItem"),
            ("New tab", "MenuItem"),
            ("Customize and control Google Chrome", "Button"),
        ] {
            assert!(!opens_browser_page_item(n, k), "{n} {k}");
        }
    }

    /// A browser's developer tools are known by their page's address, their window's title and
    /// the menu items that open them; the frame's Close controls and Paste items by their names.
    #[test]
    fn devtools_frame_close_controls_and_paste_items_are_known_by_name() {
        for u in [
            "devtools://devtools/bundled/devtools_app.html",
            "DevTools://x",
            "chrome-devtools://devtools/x",
            "chrome://devtools/content/framework/toolbox.xhtml",
            "about:devtools-toolbox?type=tab",
            "about:debugging#/runtime/this-firefox",
            "chrome://inspect",
            "edge://inspect/#devices",
            "brave://inspect",
        ] {
            assert!(devtools_url(u), "{u}");
        }
        for u in [
            "https://devtools.example.com",
            "about:blank",
            "edge://settings",
            "https://example.com/inspect",
            "chrome://inspector-of-nothing",
            "",
        ] {
            assert!(!devtools_url(u), "{u}");
        }
        for t in [
            "DevTools - x.com/home",
            "DevTools",
            "Developer Tools - https://a.b",
            "Developer Tools \u{2014} Example \u{2014} https://a.b/",
            "Browser Toolbox",
            "Multiprocess Browser Toolbox",
            "Browser Console",
        ] {
            assert!(devtools_title(t), "{t}");
        }
        for t in [
            "Home / X - Microsoft Edge",
            "DevTools tips - YouTube",
            "Chrome DevTools - Google Search",
        ] {
            assert!(!devtools_title(t), "{t}");
        }
        for (n, k) in [
            ("Developer tools", "MenuItem"),
            ("Developer tools\tCtrl+Shift+I", "MenuItem"),
            ("Inspect", "MenuItem"),
            ("Web Developer Tools", "MenuItem"),
            ("Browser Console", "MenuItem"),
            // Firefox's More tools menu
            ("Remote Debugging", "MenuItem"),
            ("Responsive Design Mode", "MenuItem"),
            ("Browser Toolbox", "MenuItem"),
            ("Multiprocess Browser Toolbox", "MenuItem"),
        ] {
            assert!(opens_devtools_item(n, k), "{n}");
        }
        for (n, k) in [
            ("Inspect", "Text"),
            ("Developer tools", "Hyperlink"),
            ("Tools", "MenuItem"),
        ] {
            assert!(!opens_devtools_item(n, k), "{n} {k}");
        }
        for (n, k) in [
            ("Close", "Button"),
            ("Close tab", "Button"),
            ("Close window", "MenuItem"),
            ("Close other tabs", "MenuItem"),
            ("Exit", "MenuItem"),
            ("Quit Firefox", "MenuItem"),
        ] {
            assert!(closes_from_frame(n, k), "{n}");
        }
        for (n, k) in [
            ("Closed captions", "Button"),
            ("Close", "Text"),
            ("Close", "TabItem"),
        ] {
            assert!(!closes_from_frame(n, k), "{n} {k}");
        }
        for (n, k) in [
            ("Paste", "MenuItem"),
            ("Paste\tCtrl+V", "MenuItem"),
            ("Paste as plain text", "MenuItem"),
        ] {
            assert!(paste_item(n, k), "{n}");
        }
        for (n, k) in [
            ("Paste", "Text"),
            ("Pastebin", "MenuItem"),
            ("Copy", "MenuItem"),
        ] {
            assert!(!paste_item(n, k), "{n} {k}");
        }
        assert!(DEVTOOLS.starts_with("that is the browser's developer tools"));
        assert!(PASTE.contains("web action=upload"));
    }

    /// An upload's path is a plain one on a drive of this PC before anything on the disk is
    /// touched: no network or device path in any spelling, no relative path, no shortcut, no
    /// stream.
    #[test]
    fn an_uploads_path_is_a_local_drive_letters_before_the_disk_is_touched() {
        for p in [
            r"\\server\share\a.jpg",
            r"\\?\C:\a.jpg",
            r"\\.\pipe\x",
            r"\\?\UNC\server\share\a.jpg",
            "//server/share/a.jpg",
            r"\/server\a.jpg",
            r"/\server\a.jpg",
            " \\\\server\\a.jpg",
        ] {
            let why = upload_path_refusal(p).expect(p);
            assert!(why.contains("a network or device path"), "{p}: {why}");
        }
        for p in [
            "a.jpg",
            r"Pictures\a.jpg",
            r"\a.jpg",
            "C:a.jpg",
            "/c/a.jpg",
            "",
        ] {
            let why = upload_path_refusal(p).expect(p);
            assert!(why.contains("give the full path"), "{p}: {why}");
        }
        for p in [r"C:\x\Photo.LNK", r"C:\x\site.url"] {
            let why = upload_path_refusal(p).expect(p);
            assert!(
                why.contains("a shortcut: give the file it points to"),
                "{p}: {why}"
            );
        }
        for p in [r"C:\x\a.jpg:secret", r"C:\x\a*.jpg", r"C:\x\a?.jpg"] {
            assert!(upload_path_refusal(p).is_some(), "{p}");
        }
        for p in [
            r"C:\Users\pat\Pictures\trip.jpg",
            "D:/photos/a.png",
            r"e:\a b\c.pdf",
        ] {
            assert_eq!(upload_path_refusal(p), None, "{p}");
        }
    }

    /// On a chat site a bare Enter in its box sends: asked, on the whole site or only on its
    /// messages' pages.
    #[test]
    fn enter_sends_on_chat_sites_and_their_message_pages_only() {
        for u in [
            "https://discord.com/channels/1/2",
            "https://app.slack.com/client/T1/C2",
            "https://web.whatsapp.com/",
            "https://web.telegram.org/a/#123",
            "https://www.messenger.com/t/1",
            "https://teams.microsoft.com/v2/",
            "https://teams.live.com/v2/",
            "https://chat.google.com/room/x",
            "https://x.com/messages",
            "https://x.com/messages/123-456",
            "https://www.instagram.com/direct/t/1",
            "https://www.linkedin.com/messaging/thread/1/",
            "https://www.facebook.com/messages/t/1",
        ] {
            assert!(enter_sends(u), "{u}");
        }
        for u in [
            "https://x.com/home",
            "https://x.com/messagesfoo",
            "https://www.instagram.com/p/1",
            "https://www.linkedin.com/feed/",
            "https://www.facebook.com/",
            "https://discord.com.evil.example/channels",
            "https://slack.com/",
            "",
        ] {
            assert!(!enter_sends(u), "{u}");
        }
    }

    /// More names post on the sites that use them; Submit and Save never do; with no site
    /// known a post word counts; a tab or a text named Posts never asks.
    #[test]
    fn more_post_names_more_kinds_and_an_unknown_site_fails_closed() {
        for (n, k, h) in [
            ("Comment", "Button", "www.reddit.com"),
            ("Reply", "Button", "old.reddit.com"),
            ("Reply", "Button", "www.youtube.com"),
            ("Comment", "Button", "www.linkedin.com"),
            ("Repost", "Button", "www.linkedin.com"),
            ("Comment", "Button", "github.com"),
            ("Close with comment", "Button", "github.com"),
            ("Submit review", "Button", "github.com"),
            ("Create pull request", "SplitButton", "github.com"),
            ("Submit new issue", "Button", "github.com"),
            ("Send to everyone now", "Button", "pat.substack.com"),
            ("Post", "Group", "x.com"),
            ("Post", "Custom", "x.com"),
            ("Post", "ListItem", "x.com"),
            ("Post", "SplitButton", "x.com"),
        ] {
            assert!(publishes(n, k, Some(h), true), "{n} {k} {h}");
        }
        for (n, k, h) in [
            ("Create", "Button", "github.com"),
            ("Submit", "Button", "github.com"),
            ("Save", "Button", "www.linkedin.com"),
            ("Posts", "TabItem", "x.com"),
            ("Posts", "Text", "x.com"),
            ("Post", "Text", "x.com"),
            ("Comment", "Button", "www.amazon.com"),
        ] {
            assert!(!publishes(n, k, Some(h), true), "{n} {k} {h}");
        }
        // no site known: any post word counts
        for n in ["Reply", "Comment", "Repost", "Post"] {
            assert!(publishes(n, "Button", None, true), "{n}");
            assert!(publishes(n, "Button", Some(""), true), "{n}");
        }
        assert!(!publishes("Save", "Button", None, true));
        assert_eq!(
            post_question("Reply", "", None, "", &[]),
            "Post this as you?\n\n\"Reply\""
        );
    }

    /// A mail's To and Subject boxes are known by their names in the languages covered.
    #[test]
    fn a_mails_to_and_subject_boxes_are_known_by_name() {
        for n in [
            "To",
            "to",
            "Recipients",
            "To recipients",
            "Para",
            "An",
            "À",
            "Aan",
            "Empfänger",
        ] {
            assert_eq!(mail_field(n), Some("To"), "{n}");
        }
        for n in [
            "Subject",
            "Add a subject",
            "Asunto",
            "Betreff",
            "Objet",
            "Onderwerp",
        ] {
            assert_eq!(mail_field(n), Some("Subject"), "{n}");
        }
        for n in ["Cc", "Bcc", "Message body", "Search", "Today", ""] {
            assert_eq!(mail_field(n), None, "{n}");
        }
    }

    /// A No holds five minutes: the same post (site and button) or upload (site and files) is
    /// refused unasked meanwhile; another button, site or file is asked.
    #[cfg(windows)]
    #[test]
    fn a_no_holds_five_minutes_for_the_same_question_only() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let key = post_key(Some("hold-a.example"), "Post");
        assert_eq!(said_no(&key, t0), None);
        remember_no(&key, t0);
        assert_eq!(
            said_no(&key, t0 + Duration::from_secs(90)),
            Some(Duration::from_secs(90))
        );
        assert_eq!(
            said_no(&post_key(Some("hold-a.example"), "post"), t0),
            Some(Duration::ZERO)
        );
        assert_eq!(
            said_no(&post_key(Some("hold-a.example"), "Reply"), t0),
            None
        );
        assert_eq!(said_no(&post_key(Some("hold-b.example"), "Post"), t0), None);
        assert_eq!(said_no(&key, t0 + NO_HOLDS), None);
        let files = |p: &str| vec![p.to_string()];
        let up = upload_key(Some("hold-a.example"), &files(r"C:\x\a.jpg"));
        remember_no(&up, t0);
        assert!(
            said_no(
                &upload_key(Some("hold-a.example"), &files(r"C:\X\A.jpg")),
                t0
            )
            .is_some()
        );
        assert_eq!(
            said_no(
                &upload_key(Some("hold-a.example"), &files(r"C:\x\b.jpg")),
                t0
            ),
            None
        );
        assert_eq!(ago_text(Duration::from_secs(42)), "42 s");
        assert_eq!(ago_text(Duration::from_secs(130)), "2 min");

        // through the question: a No is remembered, and the next ask is refused unasked (the
        // test's own settings: both questions on)
        crate::desktop::TEST_SETTINGS.with(|s| *s.borrow_mut() = Some("{}".into()));
        ASKED.with(|a| a.borrow_mut().clear());
        ask::TEST_REMEMBERS.with(|r| r.set(true));
        let first = owner_posts("Post", "Home", Some("hold-c.example"), "hi", &[]).unwrap_err();
        assert!(first.contains("asked (test)"), "{first}");
        let again = owner_posts("Post", "Home", Some("hold-c.example"), "hi", &[]).unwrap_err();
        assert!(
            again.starts_with("asked 0 s ago: the owner said no. Nothing was posted"),
            "{again}"
        );
        let sent = owner_sends("Chat", Some("hold-c.example"), "hi").unwrap_err();
        assert!(sent.contains("asked (test)"), "{sent}");
        let again = owner_sends("Chat", Some("hold-c.example"), "hi").unwrap_err();
        assert!(
            again.starts_with("asked 0 s ago: the owner said no. Nothing was sent"),
            "{again}"
        );
        ask::TEST_REMEMBERS.with(|r| r.set(false));
        crate::desktop::TEST_SETTINGS.with(|s| *s.borrow_mut() = None);
        assert_eq!(ASKED.with(|a| a.borrow().len()), 2);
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

    #[cfg(windows)]
    #[test]
    fn the_box_lays_a_question_out_by_its_paragraphs() {
        // a purchase: what is asked, then the page and the site
        let q = question("Buy now", "Checkout - Google Chrome", Some("shop.example"));
        assert_eq!(
            ask::parts(&q),
            (
                "Press \u{201C}Buy now\u{201D}?",
                "Checkout\nshop.example",
                ""
            )
        );
        // a post: the text about to go out is the third part, its own paragraphs kept
        let q = post_question("Post", "Home / X", Some("x.com"), "one\n\ntwo", &[]);
        let (asked, at, out) = ask::parts(&q);
        assert_eq!(asked, "Post this as you on x.com?");
        assert_eq!(at, "\"Post\" - Home / X");
        assert_eq!(out, "\"one two\"");
        assert_eq!(ask::parts("Only this?"), ("Only this?", "", ""));
    }

    #[cfg(windows)]
    #[test]
    fn the_box_counts_down_and_picks_readable_words() {
        assert_eq!(ask::clock(90_000, 0), "Closes in 90 s");
        assert_eq!(ask::clock(90_000, 1), "Closes in 90 s");
        assert_eq!(ask::clock(90_000, 89_001), "Closes in 1 s");
        assert_eq!(ask::clock(90_000, 95_000), "Closes in 0 s");
        // black words on a light accent, white on a dark one
        assert!(ask::bright(0x60CDFF) && ask::bright(0xFFFFFF));
        assert!(!ask::bright(0x005FB8) && !ask::bright(0x000000));
        assert_eq!(ask::mix(0xFFFFFF, 0x000000, 256), 0xFFFFFF);
        assert_eq!(ask::mix(0xFFFFFF, 0x000000, 0), 0x000000);
        assert_eq!(ask::mix(0xFF0000, 0x0000FF, 128), 0x7F007F);
    }

    /// Pictures of the box, for looking at a change to it: with `CLIPPY_ASK_SHOTS` set to a
    /// folder, each kind of question is shown on a desktop of the test's own (nothing on the
    /// owner's screen) and saved there as a PNG. Without it, nothing is done.
    #[cfg(windows)]
    #[test]
    fn the_box_as_pictures() {
        let Some(folder) = std::env::var_os("CLIPPY_ASK_SHOTS") else {
            return;
        };
        let folder = std::path::PathBuf::from(folder);
        let long = "Computer-use agents take over your mouse and screen.\n\nSo I built clippy: your AI agent gets its own hidden Windows desktop. It opens real apps and browsers there, reads them as text and clicks with no pointer. You keep working.\n\nhttps://github.com/Wrumple/clippy";
        let file = Upload {
            name: "demo.gif".into(),
            size: 514_921,
            folder: r"C:\Users\you\clippy\assets".into(),
        };
        let shots = [
            (
                "spend",
                question(
                    "Place your order",
                    "Checkout - Google Chrome",
                    Some("shop.example"),
                ),
            ),
            (
                "post",
                post_question("Post", "Home / X", Some("x.com"), long, &[]),
            ),
            (
                "upload",
                upload_question(std::slice::from_ref(&file), Some("x.com")),
            ),
            (
                "lend",
                crate::grant::question("Microsoft Edge", "Inbox - Mail - Microsoft Edge"),
            ),
        ];
        // each question in the PC's own theme and scale, then one in the other theme and one
        // at 150%
        let own = shots.iter().map(|(n, t)| (n.to_string(), t.clone(), None));
        let post = &shots[1].1;
        let more = [
            ("post-light".to_string(), post.clone(), Some((true, 96))),
            ("post-dark".to_string(), post.clone(), Some((false, 96))),
            (
                "post-dark-150".to_string(),
                post.clone(),
                Some((false, 144)),
            ),
            (
                "post-light-150".to_string(),
                post.clone(),
                Some((true, 144)),
            ),
        ];
        // with CLIPPY_ASK_SHOTS_REAL set too, one more is shown on the owner's own screen for
        // a moment and copied from it: the corners and the shadow are Windows' to draw
        let real = std::env::var_os("CLIPPY_ASK_SHOTS_REAL")
            .map(|_| ("post-real".to_string(), post.clone(), None));
        for (name, text, face) in own.chain(more).chain(real).collect::<Vec<_>>() {
            let to = folder.join(format!("ask-{name}.png"));
            let on_screen = name == "post-real";
            std::thread::spawn(move || {
                let d = (!on_screen).then(|| {
                    let d = crate::desktop::Desk::create("clippy-ask-shots").unwrap();
                    d.enter().unwrap();
                    d
                });
                ask::TEST_FACE.with(|f| f.set(face));
                ask::ask_box(&text, 90_000, 0, &|h| {
                    use windows::Win32::Foundation::{LPARAM, WPARAM};
                    use windows::Win32::Graphics::Gdi::UpdateWindow;
                    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    let frame = crate::capture::window_rect(h).unwrap();
                    // SAFETY: a window of this test and its two buttons, painted before they
                    // are pictured.
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
                        let _ = UpdateWindow(h);
                        for id in [ask::IDYES, ask::IDNO] {
                            if let Ok(b) = GetDlgItem(Some(h), id) {
                                let _ = UpdateWindow(b);
                            }
                        }
                    }
                    let img = if on_screen {
                        // Windows fades a new window in
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        let around = crate::util::Rect::new(
                            frame.l - 48,
                            frame.t - 48,
                            frame.r + 48,
                            frame.b + 48,
                        );
                        crate::capture::grab_screen(around).unwrap()
                    } else {
                        // a window on a desktop this new is sometimes pictured black at first
                        let mut img = crate::capture::grab_window(h, frame).unwrap();
                        for _ in 0..20 {
                            if !img.black() {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(25));
                            img = crate::capture::grab_window(h, frame).unwrap();
                        }
                        img
                    };
                    let png = crate::capture::encode(&img, crate::capture::Format::Png).unwrap();
                    std::fs::write(&to, png).unwrap();
                    // SAFETY: a message to a window of this test.
                    unsafe {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                });
                drop(d);
            })
            .join()
            .unwrap();
        }
    }
}
