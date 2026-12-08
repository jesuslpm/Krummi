//! The data of the errors of queries (CS10 of the queries PRD, CU19 of the single-table queries PRD).
//!
//! A query error is one object, the same in Rust and in the documents of the tools: its class, the code of an invalid
//! document, the path of the failure (an RFC 6901 JSON Pointer into the submitted document) or the line and column of
//! a malformed one, what was expected, what was found, an English message and, for a failure of the store while an
//! execution reads it, the engine's error under it.

use std::fmt;

use crate::{Error, ErrorKind};

/// The code of an [`ErrorKind::InvalidDocument`] error (the table of codes of the single-table queries PRD and the table
/// of the plans' codes of the plans and explain PRD), in the order of its phases: syntax, structure, binding, types and,
/// for plans, invariants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocumentCode {
    /// Not well-formed JSON, or not UTF-8; the error has a line and a column instead of a path.
    MalformedJson,
    /// Larger than the `document_bytes` budget; the path is `""`.
    TooLarge,
    /// Deeper than the JSON nesting ceiling or the `depth` budget; `found` says which.
    TooDeep,
    /// A member repeated in an object; `found` names it and the path is the object.
    DuplicateMember,
    /// A `krummi` member that is not a kind and a version, a kind not accepted there, or a version the reader does not
    /// know or that is later than it.
    UnsupportedVersion,
    /// A construct removed by a version; `found` names it with the version that removed it.
    RemovedConstruct,
    /// A member that does not belong there; `expected` names what does.
    UnknownMember,
    /// A required member is missing; `expected` names it and the path is the object.
    MissingMember,
    /// An operation the version does not have.
    UnknownOp,
    /// A JSON value of another kind than expected.
    WrongKind,
    /// A value of `fn` or `nulls` that does not exist.
    InvalidOption,
    /// A type descriptor that is not valid.
    InvalidType,
    /// A step of a path that is neither a name nor a position from 0 to 4294967295, or a path with no steps or more
    /// than 128 (TJ18 of the text and JSON conditions PRD).
    InvalidPath,
    /// An `elem` operand outside a quantifier or next to `col` or `path`, or a quantifier with `col` inside a `where`;
    /// `expected` names the member that belongs there and `found` the one that does not (TJ18).
    MisplacedElem,
    /// An `and` or `or` with fewer than two arguments, or an empty `columns`, `keys` or `aggregates`.
    InvalidArity,
    /// The chain of nodes breaks the order of CU2.
    InvalidChain,
    /// More nodes and expressions than the `nodes` budget; the path is `""`.
    TooManyNodes,
    /// More parameters than the `params` budget; the path is `/params`.
    TooManyParams,
    /// A reference to a parameter that does not exist.
    InvalidParamRef,
    /// A declared parameter that is not used; the path is its declaration.
    UnusedParam,
    /// A parameter name, projected column, sort key column or `as` name repeated; the path is the second one.
    DuplicateName,
    /// `args` of another length than `params`.
    InvalidArgs,
    /// An empty or too long `table`, or an `as` that breaks the rules of column names.
    InvalidName,
    /// A `bind` whose identities are not 16 lowercase hexadecimal digits, or that does not have exactly the columns the
    /// query uses.
    InvalidBind,
    /// A plan's `refs` with an identity or a state that is not 16 lowercase hexadecimal digits, a `schema_version` that
    /// is not a non-negative integer, other than one table, or not exactly the columns and indexes of PE2; or a `table`,
    /// `index` or name of `cols` of a scan or a lookup that is not in `refs`.
    InvalidRefs,
    /// More entries in the `ranges` of a plan than the `ranges` budget; the path is `""`.
    TooManyRanges,
    /// When rewriting an explanation, a `node` that does not point at an operator of its plan, or not one entry per
    /// operator; the path is the `node` or `nodes`.
    InvalidDiagnostics,
    /// A column the table does not have, in a document without `bind`.
    UnknownColumn,
    /// An interval of a plan with more elements in `eq` than its key has columns, or with bounds when `eq` already
    /// covers the whole key; the path is the interval.
    InvalidRange,
    /// A parameter that does not match its column, a `count` or `offset` that is not `u64`, or an operation that its
    /// column does not admit.
    TypeMismatch,
    /// An operator of a plan that uses a column its input does not give, or a `cols` that names a column its scan
    /// cannot give; the path is the name.
    UnavailableColumn,
    /// The input of a `key_lookup`, `top_k`, `key_union` or `key_intersect` that does not give the whole primary key
    /// of the table; the path is the input.
    MissingKey,
}

impl DocumentCode {
    /// The code's name in the error object, such as `"unknown_column"`.
    pub fn name(self) -> &'static str {
        match self {
            DocumentCode::MalformedJson => "malformed_json",
            DocumentCode::TooLarge => "too_large",
            DocumentCode::TooDeep => "too_deep",
            DocumentCode::DuplicateMember => "duplicate_member",
            DocumentCode::UnsupportedVersion => "unsupported_version",
            DocumentCode::RemovedConstruct => "removed_construct",
            DocumentCode::UnknownMember => "unknown_member",
            DocumentCode::MissingMember => "missing_member",
            DocumentCode::UnknownOp => "unknown_op",
            DocumentCode::WrongKind => "wrong_kind",
            DocumentCode::InvalidOption => "invalid_option",
            DocumentCode::InvalidType => "invalid_type",
            DocumentCode::InvalidPath => "invalid_path",
            DocumentCode::MisplacedElem => "misplaced_elem",
            DocumentCode::InvalidArity => "invalid_arity",
            DocumentCode::InvalidChain => "invalid_chain",
            DocumentCode::TooManyNodes => "too_many_nodes",
            DocumentCode::TooManyParams => "too_many_params",
            DocumentCode::InvalidParamRef => "invalid_param_ref",
            DocumentCode::UnusedParam => "unused_param",
            DocumentCode::DuplicateName => "duplicate_name",
            DocumentCode::InvalidArgs => "invalid_args",
            DocumentCode::InvalidName => "invalid_name",
            DocumentCode::InvalidBind => "invalid_bind",
            DocumentCode::InvalidRefs => "invalid_refs",
            DocumentCode::TooManyRanges => "too_many_ranges",
            DocumentCode::InvalidDiagnostics => "invalid_diagnostics",
            DocumentCode::UnknownColumn => "unknown_column",
            DocumentCode::InvalidRange => "invalid_range",
            DocumentCode::TypeMismatch => "type_mismatch",
            DocumentCode::UnavailableColumn => "unavailable_column",
            DocumentCode::MissingKey => "missing_key",
        }
    }
}

/// A member `expected` or `found` of a query error.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Detail {
    /// A text, written in the error object as a JSON string.
    Text(Box<str>),
    /// A JSON value as it is written in a document, such as a value of `args`.
    Json(Box<str>),
    /// JSON's `null`, such as the identity of a table that no longer exists.
    Null,
}

impl Detail {
    /// A text detail.
    pub fn text(text: impl Into<Box<str>>) -> Detail {
        Detail::Text(text.into())
    }
}

impl fmt::Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Detail::Text(text) | Detail::Json(text) => f.write_str(text),
            Detail::Null => f.write_str("null"),
        }
    }
}

/// The data of an [`Error::Query`]: an error of a query document, of a statement or of an execution.
#[derive(Debug)]
pub struct QueryError {
    /// The class: [`ErrorKind::InvalidDocument`], [`ErrorKind::LimitExceeded`], [`ErrorKind::Cancelled`],
    /// [`ErrorKind::Timeout`], [`ErrorKind::InvalidValue`], [`ErrorKind::DifferentSchema`],
    /// [`ErrorKind::InvalidOptions`], [`ErrorKind::Misuse`], or the class of [`QueryError::cause`].
    pub class: ErrorKind,
    /// The code, only for [`ErrorKind::InvalidDocument`].
    pub code: Option<DocumentCode>,
    /// The JSON Pointer of the failure in the submitted document, or of the node whose work failed; `None` for a
    /// malformed document, a deadline, a cancellation and errors with no place in a document.
    pub path: Option<Box<str>>,
    /// The line and column of a malformed document, counted from 1 as `serde_json` counts them.
    pub position: Option<(u64, u64)>,
    /// What was expected.
    pub expected: Option<Detail>,
    /// What was found.
    pub found: Option<Detail>,
    /// The English message.
    pub message: Box<str>,
    /// The engine's error under this one, such as the damage that a scan found.
    pub cause: Option<Box<Error>>,
}

impl QueryError {
    /// An error of `class` with `message` and no other data.
    pub fn new(class: ErrorKind, message: impl Into<Box<str>>) -> QueryError {
        QueryError {
            class,
            code: None,
            path: None,
            position: None,
            expected: None,
            found: None,
            message: message.into(),
            cause: None,
        }
    }

    /// An invalid document error with `code` at `path`: every code but [`DocumentCode::MalformedJson`], which has a
    /// line and a column instead of a path ([`QueryError::malformed`]).
    pub fn document(
        code: DocumentCode,
        path: impl Into<Box<str>>,
        expected: Option<Detail>,
        found: Option<Detail>,
        message: impl Into<Box<str>>,
    ) -> QueryError {
        QueryError {
            code: Some(code),
            path: Some(path.into()),
            expected,
            found,
            ..QueryError::new(ErrorKind::InvalidDocument, message)
        }
    }

    /// The [`DocumentCode::MalformedJson`] error of a document that is not well-formed JSON or not UTF-8, at `line` and
    /// `column`, with no path, `expected` or `found`.
    pub fn malformed(line: u64, column: u64, message: impl Into<Box<str>>) -> QueryError {
        QueryError {
            code: Some(DocumentCode::MalformedJson),
            position: Some((line, column)),
            ..QueryError::new(ErrorKind::InvalidDocument, message)
        }
    }

    /// `self` at `path`.
    pub fn at(mut self, path: impl Into<Box<str>>) -> QueryError {
        self.path = Some(path.into());
        self
    }

    /// `self` with `expected`.
    pub fn expected(mut self, expected: Detail) -> QueryError {
        self.expected = Some(expected);
        self
    }

    /// `self` with `found`.
    pub fn found(mut self, found: Detail) -> QueryError {
        self.found = Some(found);
        self
    }

    /// `error` of the engine at the node `path` of an execution, keeping its class.
    pub fn engine(error: Error, path: Option<Box<str>>) -> QueryError {
        let (class, message) = (error.kind(), error.to_string());
        QueryError {
            path,
            cause: Some(Box::new(error)),
            ..QueryError::new(class, message)
        }
    }

    /// The same error with the same data.
    pub fn duplicate(&self) -> QueryError {
        QueryError {
            class: self.class,
            code: self.code,
            path: self.path.clone(),
            position: self.position,
            expected: self.expected.clone(),
            found: self.found.clone(),
            message: self.message.clone(),
            cause: self.cause.as_ref().map(|c| Box::new(c.duplicate())),
        }
    }

    /// The error itself.
    pub fn into_error(self) -> Error {
        Error::Query(Box::new(self))
    }
}

impl From<QueryError> for Error {
    fn from(error: QueryError) -> Error {
        error.into_error()
    }
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl ErrorKind {
    /// The class's name in the error object of the queries (the table of classes of the single-table queries PRD),
    /// such as `"invalid_document"`.
    pub fn class_name(self) -> &'static str {
        match self {
            ErrorKind::Access => "access",
            ErrorKind::StoreInUse => "store_in_use",
            ErrorKind::NotAStore => "not_a_store",
            ErrorKind::Damaged => "damaged",
            ErrorKind::DifferentFormat => "different_format",
            ErrorKind::DiskFull => "disk_full",
            ErrorKind::Io => "io",
            ErrorKind::InvalidOptions => "invalid_options",
            ErrorKind::MaxSize => "max_size",
            ErrorKind::OutOfMemory => "out_of_memory",
            ErrorKind::Timeout => "timeout",
            ErrorKind::Misuse => "misuse",
            ErrorKind::InvalidSize => "invalid_size",
            ErrorKind::DifferentTreeType => "different_type",
            ErrorKind::TreeNotFound => "not_found",
            ErrorKind::TreeAlreadyExists => "already_exists",
            ErrorKind::InvalidValue => "invalid_value",
            ErrorKind::DuplicateKey => "duplicate_key",
            ErrorKind::DifferentSchema => "different_schema",
            ErrorKind::InvalidSchema => "invalid_schema",
            ErrorKind::InvalidDocument => "invalid_document",
            ErrorKind::LimitExceeded => "limit_exceeded",
            ErrorKind::Cancelled => "cancelled",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The class names are those of the table of classes of the single-table queries PRD (CU19).
    #[test]
    fn class_names_follow_the_table_of_classes() {
        let names = [
            (ErrorKind::Access, "access"),
            (ErrorKind::StoreInUse, "store_in_use"),
            (ErrorKind::NotAStore, "not_a_store"),
            (ErrorKind::Damaged, "damaged"),
            (ErrorKind::DifferentFormat, "different_format"),
            (ErrorKind::DiskFull, "disk_full"),
            (ErrorKind::Io, "io"),
            (ErrorKind::InvalidOptions, "invalid_options"),
            (ErrorKind::MaxSize, "max_size"),
            (ErrorKind::OutOfMemory, "out_of_memory"),
            (ErrorKind::Timeout, "timeout"),
            (ErrorKind::Misuse, "misuse"),
            (ErrorKind::InvalidSize, "invalid_size"),
            (ErrorKind::DifferentTreeType, "different_type"),
            (ErrorKind::TreeNotFound, "not_found"),
            (ErrorKind::TreeAlreadyExists, "already_exists"),
            (ErrorKind::InvalidValue, "invalid_value"),
            (ErrorKind::DuplicateKey, "duplicate_key"),
            (ErrorKind::DifferentSchema, "different_schema"),
            (ErrorKind::InvalidSchema, "invalid_schema"),
            (ErrorKind::InvalidDocument, "invalid_document"),
            (ErrorKind::LimitExceeded, "limit_exceeded"),
            (ErrorKind::Cancelled, "cancelled"),
        ];
        for (kind, name) in names {
            assert_eq!(kind.class_name(), name);
        }
    }

    /// Every code has the name of the table of codes of the single-table queries PRD or of the plans' codes.
    #[test]
    fn code_names_follow_the_table_of_codes() {
        use DocumentCode as C;
        let names = [
            (C::MalformedJson, "malformed_json"),
            (C::TooLarge, "too_large"),
            (C::TooDeep, "too_deep"),
            (C::DuplicateMember, "duplicate_member"),
            (C::UnsupportedVersion, "unsupported_version"),
            (C::RemovedConstruct, "removed_construct"),
            (C::UnknownMember, "unknown_member"),
            (C::MissingMember, "missing_member"),
            (C::UnknownOp, "unknown_op"),
            (C::WrongKind, "wrong_kind"),
            (C::InvalidOption, "invalid_option"),
            (C::InvalidType, "invalid_type"),
            (C::InvalidArity, "invalid_arity"),
            (C::InvalidChain, "invalid_chain"),
            (C::TooManyNodes, "too_many_nodes"),
            (C::TooManyParams, "too_many_params"),
            (C::InvalidParamRef, "invalid_param_ref"),
            (C::UnusedParam, "unused_param"),
            (C::DuplicateName, "duplicate_name"),
            (C::InvalidArgs, "invalid_args"),
            (C::InvalidName, "invalid_name"),
            (C::InvalidBind, "invalid_bind"),
            (C::InvalidRefs, "invalid_refs"),
            (C::TooManyRanges, "too_many_ranges"),
            (C::InvalidDiagnostics, "invalid_diagnostics"),
            (C::UnknownColumn, "unknown_column"),
            (C::InvalidRange, "invalid_range"),
            (C::TypeMismatch, "type_mismatch"),
            (C::UnavailableColumn, "unavailable_column"),
            (C::MissingKey, "missing_key"),
        ];
        for (code, name) in names {
            assert_eq!(code.name(), name);
        }
    }

    /// A malformed document has a line and a column and no path.
    #[test]
    fn a_malformed_document_has_a_position_and_no_path() {
        let error = QueryError::malformed(2, 11, "not JSON");
        assert_eq!(error.code, Some(DocumentCode::MalformedJson));
        assert_eq!(error.class, ErrorKind::InvalidDocument);
        assert_eq!((error.path, error.position), (None, Some((2, 11))));
    }

    /// A query error is an engine error of its class, with its message, and a duplicate keeps every datum, its cause
    /// included.
    #[test]
    fn a_query_error_keeps_its_class_and_data() {
        let error: Error = QueryError::document(
            DocumentCode::UnknownColumn,
            "/root/input/predicate/col",
            Some(Detail::text("a column of table customers")),
            Some(Detail::text("creatd")),
            "unknown column creatd in table customers",
        )
        .into();
        assert_eq!(error.kind(), ErrorKind::InvalidDocument);
        assert_eq!(
            error.to_string(),
            "unknown column creatd in table customers"
        );
        let copy = error.duplicate();
        let query = copy.query().unwrap();
        assert_eq!(query.code, Some(DocumentCode::UnknownColumn));
        assert_eq!(query.path.as_deref(), Some("/root/input/predicate/col"));
        assert_eq!(query.found, Some(Detail::text("creatd")));
        let error = QueryError::engine(
            Error::Damaged {
                folder: None,
                page: Some(7),
            },
            Some("/root/input".into()),
        )
        .into_error();
        assert_eq!(error.kind(), ErrorKind::Damaged);
        for error in [error.duplicate(), error] {
            let cause = std::error::Error::source(&error).unwrap();
            let cause = cause.downcast_ref::<Error>().unwrap();
            assert!(matches!(cause, Error::Damaged { page: Some(7), .. }));
            assert_eq!(error.query().unwrap().path.as_deref(), Some("/root/input"));
        }
    }
}
