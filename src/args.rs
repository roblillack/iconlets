//! getopt(3)-style option parsing.

/// Parses `args` (without the program name) against `spec`, a getopt option
/// string such as `"wd:"`, calling `handle` with each option and its argument
/// (`""` for options without one). Grouped flags (`-wd :0`) and attached
/// arguments (`-d:0`) work; `--` ends the options. There are no positional
/// arguments.
///
/// Returns false on any error, including `handle` returning false.
pub(crate) fn getopt(
    args: impl IntoIterator<Item = String>,
    spec: &str,
    mut handle: impl FnMut(char, &str) -> bool,
) -> bool {
    let known = |c: char| c != ':' && spec.contains(c);
    let takes_arg = |c: char| {
        spec.find(c)
            .is_some_and(|i| spec[i + c.len_utf8()..].starts_with(':'))
    };

    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            return args.next().is_none();
        }
        let Some(opts) = arg.strip_prefix('-').filter(|o| !o.is_empty()) else {
            return false;
        };
        for (i, c) in opts.char_indices() {
            if !known(c) {
                return false;
            }
            if !takes_arg(c) {
                if !handle(c, "") {
                    return false;
                }
                continue;
            }
            let rest = &opts[i + c.len_utf8()..];
            let ok = if rest.is_empty() {
                args.next().is_some_and(|value| handle(c, &value))
            } else {
                handle(c, rest)
            };
            if !ok {
                return false;
            }
            break;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Option<Vec<(char, String)>> {
        let mut seen = Vec::new();
        getopt(args.iter().map(|s| s.to_string()), "wd:f:", |c, v| {
            seen.push((c, v.to_owned()));
            v != "bad"
        })
        .then_some(seen)
    }

    fn opts(list: &[(char, &str)]) -> Option<Vec<(char, String)>> {
        Some(list.iter().map(|&(c, v)| (c, v.to_owned())).collect())
    }

    #[test]
    fn parses() {
        assert_eq!(parse(&[]), opts(&[]));
        assert_eq!(
            parse(&["-w", "-d", "x", "-f", ""]),
            opts(&[('w', ""), ('d', "x"), ('f', "")])
        );
        assert_eq!(
            parse(&["-wdx", "-f%H:%M"]),
            opts(&[('w', ""), ('d', "x"), ('f', "%H:%M")])
        );
        assert_eq!(parse(&["-wd", "-w"]), opts(&[('w', ""), ('d', "-w")]));
        assert_eq!(parse(&["-w", "--"]), opts(&[('w', "")]));
    }

    #[test]
    fn rejects() {
        for args in [
            &["-x"][..],
            &["-:"],
            &["-"],
            &["foo"],
            &["-d"],
            &["-wd"],
            &["-d", "bad"],
            &["--", "foo"],
        ] {
            assert_eq!(parse(args), None, "{args:?}");
        }
    }
}
