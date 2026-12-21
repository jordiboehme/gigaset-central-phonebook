//! Changes phone numbers into a form that the phones can dial.

use crate::contact::{Contact, PHONE_FIELDS, field};

const SEPARATORS: &str = ".-_,;/\\()[]{}";

#[derive(Debug, Default, Clone)]
pub struct Format {
    pub local_country_code: String,
    pub convert: bool,
    pub remove_separators: bool,
    pub remove_spaces: bool,
}

/// Drop the optional zero in numbers like +49 (0)176. Nobody dials it together
/// with the country code, and without the brackets the number would be wrong.
fn drop_optional_zero(phone: &str) -> Option<String> {
    let number = phone.trim_start();
    let digits = number
        .strip_prefix('+')
        .or_else(|| number.strip_prefix("00"))?;
    let rest = digits.trim_start_matches(|c: char| {
        c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | '-' | '/')
    });
    let after = rest.strip_prefix("(0)")?.trim_start();
    Some(format!("{}{after}", &phone[..phone.len() - rest.len()]))
}

impl Format {
    pub fn apply(&self, phone: &str) -> String {
        let mut result = phone.to_owned();
        if (self.remove_separators || self.convert)
            && let Some(dropped) = drop_optional_zero(phone)
        {
            result = dropped;
        }
        if self.remove_separators {
            result.retain(|c| !SEPARATORS.contains(c));
        }
        if self.remove_spaces {
            result.retain(|c| !c.is_whitespace() && c != '\u{feff}');
        }
        if self.convert
            && !self.local_country_code.is_empty()
            && let Some(international) = result.strip_prefix('+')
        {
            result = match result.strip_prefix(&self.local_country_code) {
                Some(local) => format!("0{local}"),
                None => format!("00{international}"),
            };
        }
        result
    }

    /// The phone fields that change, with their new value.
    pub fn changes(&self, contact: &Contact) -> Contact {
        let changed = PHONE_FIELDS.iter().filter_map(|name| {
            let old = field(contact, name);
            let new = self.apply(old);
            (new != old).then(|| ((*name).to_owned(), new.into()))
        });
        changed.collect()
    }

    pub fn format(&self, mut contact: Contact) -> Contact {
        let changes = self.changes(&contact);
        contact.extend(changes);
        contact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Format {
        Format {
            local_country_code: "+49".into(),
            convert: true,
            remove_separators: true,
            remove_spaces: true,
        }
    }

    #[test]
    fn converts_country_codes() {
        let format = Format {
            remove_separators: false,
            remove_spaces: false,
            ..all()
        };
        assert_eq!(format.apply("+4917622289944"), "017622289944");
        assert_eq!(format.apply("+34609033953"), "0034609033953");
        assert_eq!(format.apply("017622289944"), "017622289944");
        assert_eq!(format.apply(""), "");
    }

    #[test]
    fn needs_a_country_code_to_convert() {
        let format = Format {
            local_country_code: String::new(),
            ..all()
        };
        assert_eq!(format.apply("+34 609"), "+34609");
    }

    #[test]
    fn removes_separators_and_spaces() {
        let separators = Format {
            remove_separators: true,
            ..Format::default()
        };
        assert_eq!(separators.apply("(030) 123-45.67/89"), "030 123456789");
        let spaces = Format {
            remove_spaces: true,
            ..Format::default()
        };
        assert_eq!(spaces.apply("030 123\u{a0}45"), "03012345");
        assert_eq!(all().apply("+49 (176) 222-89"), "017622289");
    }

    #[test]
    fn drops_the_optional_zero() {
        assert_eq!(all().apply("+49 (0)176 123"), "0176123");
        assert_eq!(all().apply("+43 (0) 1 234"), "00431234");
        assert_eq!(all().apply("0049 (0)176"), "0049176");
        assert_eq!(all().apply("(0) 176"), "0176");
        let separators = Format {
            remove_separators: true,
            ..Format::default()
        };
        assert_eq!(separators.apply("+49 (0)176"), "+49 176");
        assert_eq!(Format::default().apply("+49 (0)176"), "+49 (0)176");
    }
}
