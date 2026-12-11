//! `.mo` catalogs: one per locale, and the directory of all of them.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::Path;

use crate::error::{Error, ErrorKind};
use crate::plural::PluralForms;

const MAGIC: u32 = 0x9504_12de;

/// The `msgctxt` separator inside a `.mo` original string.
const CONTEXT_SEPARATOR: char = '\u{4}';

/// The translations of one locale, from one `.mo` file or several laid over each other.
///
/// Lookups follow gettext: a missing message, or one whose translation is empty, gives back the
/// `msgid` (or, for plurals, `msgid` when `n == 1` and `msgid_plural` otherwise).
///
/// ```
/// # fn mo() -> Vec<u8> { std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/locale/fr_FR/LC_MESSAGES/messages.mo")).unwrap() }
/// use laravel_rust_gettext::Catalog;
///
/// let french = Catalog::parse(&mo())?;
///
/// assert_eq!(french.gettext("Settings"), "Paramètres");
/// assert_eq!(french.ngettext("%d file", "%d files", 0), "%d fichier");
/// assert_eq!(french.gettext("Not translated"), "Not translated");
/// # Ok::<(), laravel_rust_gettext::Error>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    messages: HashMap<String, Message>,
    contexts: HashMap<String, HashMap<String, Message>>,
    plural_forms: Option<PluralForms>,
}

/// A translation: one form, or one per plural form.
#[derive(Clone, Debug)]
struct Message {
    forms: Box<[Box<str>]>,
}

impl Message {
    fn form(&self, index: usize) -> Option<&str> {
        self.forms
            .get(index)
            .map(AsRef::as_ref)
            .filter(|form| !form.is_empty())
    }
}

impl Catalog {
    /// An empty catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses the bytes of a `.mo` file, in either byte order.
    ///
    /// # Errors
    ///
    /// Fails when the bytes are not a `.mo` file or are cut short, when the catalog declares a
    /// character set other than UTF-8 or holds text that is not UTF-8, and when its
    /// `Plural-Forms` header can't be parsed.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        let reader = Reader::new(bytes)?;
        let count = reader.word(8)?;
        let originals = reader.word(12)?;
        let translations = reader.word(16)?;
        // Both tables must fit before anything is allocated for them.
        for table in [originals, translations] {
            let end = u64::from(table) + u64::from(count) * 8;
            if end > bytes.len() as u64 {
                return Err(Error::malformed(format!(
                    "the string table at offset {table} runs past the end of the file"
                )));
            }
        }

        let mut entries = Vec::with_capacity(count as usize);
        let mut header = None;
        for index in 0..count {
            let original = reader.string(originals, index)?;
            let translation = reader.string(translations, index)?;
            if original.is_empty() {
                header = Some(translation);
            } else {
                entries.push((index, original, translation));
            }
        }

        let mut catalog = Self::new();
        if let Some(header) = header {
            let header = String::from_utf8_lossy(header);
            check_charset(&header)?;
            if let Some(plural_forms) = header_field(&header, "Plural-Forms") {
                let parsed = PluralForms::parse(plural_forms)
                    .map_err(|reason| Error::new(ErrorKind::PluralForms(reason)))?;
                catalog.plural_forms = Some(parsed);
            }
        }

        for (index, original, translation) in entries {
            let invalid = |_| Error::malformed(format!("message {index} is not valid UTF-8"));
            let original = std::str::from_utf8(original).map_err(invalid)?;
            let translation = std::str::from_utf8(translation).map_err(invalid)?;
            let (context, ids) = match original.split_once(CONTEXT_SEPARATOR) {
                Some((context, ids)) => (Some(context), ids),
                None => (None, original),
            };
            // `msgid\0msgid_plural`: the singular is the key.
            let msgid = ids.split('\0').next().unwrap_or(ids);
            let forms: Box<[Box<str>]> = translation.split('\0').map(Box::from).collect();
            catalog.insert(context, msgid, Message { forms });
        }

        Ok(catalog)
    }

    /// Adds a message, unless all its forms are empty, which gettext treats as untranslated.
    fn insert(&mut self, context: Option<&str>, msgid: &str, message: Message) {
        if message.forms.iter().all(|form| form.is_empty()) {
            return;
        }
        let messages = match context {
            Some(context) => self.contexts.entry(context.to_owned()).or_default(),
            None => &mut self.messages,
        };
        messages.insert(msgid.to_owned(), message);
    }

    /// Lays a later catalog over this one: its messages replace these where both have one, and
    /// the rest of these stay.
    ///
    /// The plural rule stays this catalog's when it declared one; otherwise it becomes the later
    /// catalog's. So a locale's first file (its base catalog) decides how plurals work.
    pub fn overlay(&mut self, later: Self) {
        self.messages.extend(later.messages);
        for (context, messages) in later.contexts {
            self.contexts.entry(context).or_default().extend(messages);
        }
        if self.plural_forms.is_none() {
            self.plural_forms = later.plural_forms;
        }
    }

    /// How many messages the catalog translates, the header not included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len() + self.contexts.values().map(HashMap::len).sum::<usize>()
    }

    /// Whether the catalog translates nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The catalog's `Plural-Forms`, or `None` when it has no such header.
    #[must_use]
    pub const fn plural_forms(&self) -> Option<&PluralForms> {
        self.plural_forms.as_ref()
    }

    /// The plural form index for `n`, with `n != 1` when the catalog has no `Plural-Forms`.
    #[must_use]
    pub fn plural_index(&self, n: u64) -> usize {
        match &self.plural_forms {
            Some(forms) => forms.index(n),
            None => usize::from(n != 1),
        }
    }

    fn message(&self, context: Option<&str>, msgid: &str) -> Option<&Message> {
        match context {
            Some(context) => self.contexts.get(context)?.get(msgid),
            None => self.messages.get(msgid),
        }
    }

    /// The translation of `msgid` in `context`, or `None` when it is missing or empty.
    #[must_use]
    pub fn translation(&self, context: Option<&str>, msgid: &str) -> Option<&str> {
        self.message(context, msgid)?.form(0)
    }

    /// The plural translation for `n`, or `None` when the message, or the form `n` needs, is
    /// missing or empty.
    #[must_use]
    pub fn plural_translation(&self, context: Option<&str>, msgid: &str, n: u64) -> Option<&str> {
        self.message(context, msgid)?.form(self.plural_index(n))
    }

    /// Translates `msgid`, or returns it untranslated.
    #[must_use]
    pub fn gettext<'a>(&'a self, msgid: &'a str) -> &'a str {
        self.translation(None, msgid).unwrap_or(msgid)
    }

    /// Translates a message with plural forms for `n`, or returns `singular` when `n == 1` and
    /// `plural` otherwise.
    #[must_use]
    pub fn ngettext<'a>(&'a self, singular: &'a str, plural: &'a str, n: u64) -> &'a str {
        self.plural_translation(None, singular, n)
            .unwrap_or_else(|| untranslated(singular, plural, n))
    }

    /// Translates `msgid` in a `msgctxt`, or returns it untranslated.
    #[must_use]
    pub fn pgettext<'a>(&'a self, context: &str, msgid: &'a str) -> &'a str {
        self.translation(Some(context), msgid).unwrap_or(msgid)
    }

    /// Translates a message with plural forms in a `msgctxt`; see [`ngettext`](Self::ngettext).
    #[must_use]
    pub fn npgettext<'a>(
        &'a self,
        context: &str,
        singular: &'a str,
        plural: &'a str,
        n: u64,
    ) -> &'a str {
        self.plural_translation(Some(context), singular, n)
            .unwrap_or_else(|| untranslated(singular, plural, n))
    }
}

/// gettext's answer for a message with no translation.
pub(crate) const fn untranslated<'a>(singular: &'a str, plural: &'a str, n: u64) -> &'a str {
    if n == 1 { singular } else { plural }
}

/// Reads the words and strings of a `.mo` file without trusting any of its offsets.
struct Reader<'a> {
    bytes: &'a [u8],
    big_endian: bool,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < 28 {
            return Err(Error::malformed("it is too short to have a header"));
        }
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        let big_endian = if u32::from_le_bytes(magic) == MAGIC {
            false
        } else if u32::from_be_bytes(magic) == MAGIC {
            true
        } else {
            return Err(Error::malformed(
                "it does not start with the .mo magic number",
            ));
        };
        let reader = Self { bytes, big_endian };
        let major = reader.word(4)? >> 16;
        if major > 1 {
            return Err(Error::malformed(format!(
                "format revision {major} is not supported"
            )));
        }
        Ok(reader)
    }

    fn word(&self, offset: u32) -> Result<u32, Error> {
        let start = offset as usize;
        let bytes = start
            .checked_add(4)
            .and_then(|end| self.bytes.get(start..end))
            .ok_or_else(|| {
                Error::malformed(format!("offset {offset} is past the end of the file"))
            })?;
        let bytes = [bytes[0], bytes[1], bytes[2], bytes[3]];
        Ok(if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// The string described by entry `index` of the table at `table`.
    fn string(&self, table: u32, index: u32) -> Result<&'a [u8], Error> {
        let descriptor = u64::from(table) + u64::from(index) * 8;
        let descriptor = u32::try_from(descriptor)
            .map_err(|_| Error::malformed("a string table is too large"))?;
        let length = self.word(descriptor)?;
        let offset = self.word(
            descriptor
                .checked_add(4)
                .ok_or_else(|| Error::malformed("a string table is too large"))?,
        )?;
        let start = offset as usize;
        start
            .checked_add(length as usize)
            .and_then(|end| self.bytes.get(start..end))
            .ok_or_else(|| {
                Error::malformed(format!(
                    "message {index} points past the end of the file (offset {offset}, length {length})"
                ))
            })
    }
}

/// The value of a header field such as `Plural-Forms`, matched without regard to case.
fn header_field<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.lines().find_map(|line| {
        let (field, value) = line.split_once(':')?;
        field
            .trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim())
    })
}

/// Rejects catalogs whose `Content-Type` names a character set other than UTF-8 (or ASCII, a
/// subset). A missing charset, or gettext's `CHARSET` template placeholder, is read as UTF-8.
fn check_charset(header: &str) -> Result<(), Error> {
    let Some(content_type) = header_field(header, "Content-Type") else {
        return Ok(());
    };
    let Some(charset) = content_type
        .split(';')
        .filter_map(|part| part.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, value)| value.trim().trim_matches('"'))
    else {
        return Ok(());
    };
    let utf8 = ["utf-8", "utf8", "us-ascii", "ascii", "charset"]
        .iter()
        .any(|accepted| charset.eq_ignore_ascii_case(accepted));
    if utf8 {
        Ok(())
    } else {
        Err(Error::new(ErrorKind::Charset(charset.to_owned())))
    }
}

/// Every locale's catalog, loaded from a directory laid out as gettext's:
/// `<root>/<locale>/LC_MESSAGES/*.mo`.
///
/// Lookups take the locale's folder name, such as `de_DE`. A locale with no catalog gives every
/// message back untranslated, with the `n != 1` plural rule.
#[derive(Clone, Debug, Default)]
pub struct Catalogs {
    locales: BTreeMap<String, Catalog>,
}

impl Catalogs {
    /// No catalogs.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads every locale under `root`.
    ///
    /// Each folder of `root` with an `LC_MESSAGES` folder is a locale, named after the folder
    /// (`de_DE`, `pt_BR`, `sr_RS@latin`). Its `*.mo` files are read in file-name order and laid
    /// over each other with [`Catalog::overlay`], so a later file rewords the messages it has and
    /// leaves the rest: put `zz-custom.mo` next to `messages.mo` to change a few strings. The first
    /// file that declares `Plural-Forms` decides the locale's plural rule. A locale whose
    /// `LC_MESSAGES` has no `.mo` file is still offered, with every message untranslated, which
    /// suits the language the `msgid`s are written in. Other files and hidden folders are skipped.
    ///
    /// # Errors
    ///
    /// Fails, naming the path, when `root` is not a directory, when a folder or file can't be
    /// read, and when a `.mo` file is malformed (see [`Catalog::parse`]).
    pub fn load(root: impl AsRef<Path>) -> Result<Self, Error> {
        let root = root.as_ref();
        if !root.is_dir() {
            return Err(Error::new(ErrorKind::NotADirectory).at(root));
        }
        let mut catalogs = Self::new();
        for folder in read_dir(root)? {
            let messages = folder.join("LC_MESSAGES");
            if !messages.is_dir() {
                continue;
            }
            let Some(locale) = folder.file_name().and_then(|name| name.to_str()) else {
                let error = io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the locale folder's name is not UTF-8",
                );
                return Err(Error::io(&folder, error));
            };
            let mut catalog = Catalog::new();
            for file in read_dir(&messages)? {
                if file.extension().is_none_or(|extension| extension != "mo") || !file.is_file() {
                    continue;
                }
                let bytes = std::fs::read(&file).map_err(|error| Error::io(&file, error))?;
                catalog.overlay(Catalog::parse(&bytes).map_err(|error| error.at(&file))?);
            }
            catalogs.add(locale, catalog);
        }
        Ok(catalogs)
    }

    /// Adds a locale's catalog, laid over the one it already has, if any.
    pub fn add(&mut self, locale: impl Into<String>, catalog: Catalog) {
        match self.locales.entry(locale.into()) {
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().overlay(catalog)
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(catalog);
            }
        }
    }

    /// The loaded locales' folder names, in sorted order.
    pub fn locales(&self) -> impl Iterator<Item = &str> {
        self.locales.keys().map(String::as_str)
    }

    /// The catalog of a locale, by folder name.
    #[must_use]
    pub fn get(&self, locale: &str) -> Option<&Catalog> {
        self.locales.get(locale)
    }

    /// Translates `msgid` into `locale`; see [`Catalog::gettext`].
    #[must_use]
    pub fn gettext<'a>(&'a self, locale: &str, msgid: &'a str) -> &'a str {
        self.get(locale)
            .map_or(msgid, |catalog| catalog.gettext(msgid))
    }

    /// Translates a message with plural forms into `locale`; see [`Catalog::ngettext`].
    #[must_use]
    pub fn ngettext<'a>(
        &'a self,
        locale: &str,
        singular: &'a str,
        plural: &'a str,
        n: u64,
    ) -> &'a str {
        self.get(locale).map_or_else(
            || untranslated(singular, plural, n),
            |catalog| catalog.ngettext(singular, plural, n),
        )
    }

    /// Translates `msgid` in a `msgctxt` into `locale`; see [`Catalog::pgettext`].
    #[must_use]
    pub fn pgettext<'a>(&'a self, locale: &str, context: &str, msgid: &'a str) -> &'a str {
        self.get(locale)
            .map_or(msgid, |catalog| catalog.pgettext(context, msgid))
    }

    /// Translates a message with plural forms in a `msgctxt` into `locale`; see
    /// [`Catalog::npgettext`].
    #[must_use]
    pub fn npgettext<'a>(
        &'a self,
        locale: &str,
        context: &str,
        singular: &'a str,
        plural: &'a str,
        n: u64,
    ) -> &'a str {
        self.get(locale).map_or_else(
            || untranslated(singular, plural, n),
            |catalog| catalog.npgettext(context, singular, plural, n),
        )
    }
}

/// The entries of a directory, sorted by name, without hidden ones.
fn read_dir(path: &Path) -> Result<Vec<std::path::PathBuf>, Error> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path).map_err(|error| Error::io(path, error))? {
        let entry = entry.map_err(|error| Error::io(path, error))?;
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        entries.push(entry.path());
    }
    entries.sort();
    Ok(entries)
}
