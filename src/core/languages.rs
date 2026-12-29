#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Grammar {
    Code,
    Markup,
    Diff,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    None,
    Quoted,
    Colon,
    Equals,
    Targets,
    Style,
}

pub struct Quote {
    pub open: &'static str,
    pub close: &'static str,
    pub has_escapes: bool,
    pub is_multiline: bool,
    pub interpolation: &'static str,
}

pub struct Language {
    pub names: &'static [&'static str],
    pub grammar: Grammar,
    pub keywords: &'static str,
    pub types: &'static str,
    pub constants: &'static str,
    pub line_comments: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    pub quotes: &'static [Quote],
    pub string_prefixes: &'static str,
    pub escape: char,
    pub keys: Keys,
    pub word_marks: &'static str,
    pub variables: &'static str,
    pub attributes: &'static str,
    pub ignores_case: bool,
    pub has_nested_comments: bool,
    pub has_spaced_comments: bool,
    pub has_capital_types: bool,
    pub has_directives: bool,
    pub has_lifetimes: bool,
    pub has_macros: bool,
    pub has_regex: bool,
    pub has_bare_escapes: bool,
    pub has_prompt: bool,
    pub heredoc: &'static str,
}

const fn quote(mark: &'static str) -> Quote {
    Quote {
        open: mark,
        close: mark,
        has_escapes: true,
        is_multiline: false,
        interpolation: "",
    }
}

const fn long(mark: &'static str) -> Quote {
    Quote {
        is_multiline: true,
        ..quote(mark)
    }
}

const fn plain(mark: &'static str) -> Quote {
    pair(mark, mark)
}

const fn pair(open: &'static str, close: &'static str) -> Quote {
    Quote {
        close,
        has_escapes: false,
        ..long(open)
    }
}

const fn raw(open: &'static str, close: &'static str) -> Quote {
    Quote {
        is_multiline: false,
        ..pair(open, close)
    }
}

const fn with(interpolation: &'static str, quote: Quote) -> Quote {
    Quote {
        interpolation,
        ..quote
    }
}

const COMMON_QUOTES: &[Quote] = &[quote("\""), quote("'")];
const TRIPLE_QUOTES: &[Quote] = &[long("\"\"\""), quote("\""), quote("'")];
const SCRIPT_QUOTES: &[Quote] = &[quote("\""), quote("'"), with("${", long("`"))];
const SHELL_QUOTES: &[Quote] = &[quote("$'"), long("\""), plain("'")];

const BASE: Language = Language {
    names: &[],
    grammar: Grammar::Code,
    keywords: "",
    types: "",
    constants: "true false null",
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: COMMON_QUOTES,
    string_prefixes: "",
    escape: '\\',
    keys: Keys::None,
    word_marks: "",
    variables: "",
    attributes: "",
    ignores_case: false,
    has_nested_comments: false,
    has_spaced_comments: false,
    has_capital_types: true,
    has_directives: false,
    has_lifetimes: false,
    has_macros: false,
    has_regex: false,
    has_bare_escapes: false,
    has_prompt: false,
    heredoc: "",
};

const HASH: Language = Language {
    line_comments: &["#"],
    block_comment: None,
    ..BASE
};

const DATA: Language = Language {
    has_spaced_comments: true,
    has_capital_types: false,
    ..HASH
};

const SCRIPT: Language = Language {
    quotes: SCRIPT_QUOTES,
    constants: "true false null undefined NaN Infinity",
    word_marks: "$",
    attributes: "@",
    has_regex: true,
    ..BASE
};

const SHELL: Language = Language {
    keywords: "alias break case continue do done elif else esac eval exec exit export fi for function if in \
        local readonly return select set shift source then trap unset until while",
    constants: "true false",
    quotes: SHELL_QUOTES,
    word_marks: "-",
    variables: "$",
    has_spaced_comments: true,
    has_capital_types: false,
    has_bare_escapes: true,
    heredoc: "<<",
    ..HASH
};

pub const LANGUAGES: &[Language] = &[
    Language {
        names: &["rust", "rs"],
        keywords: "as async await break const continue crate dyn else enum extern fn for if impl in let loop \
            match mod move mut pub ref return self static struct super trait type union unsafe use where while",
        types: "Self bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize",
        constants: "true false",
        quotes: &[long("\"")],
        string_prefixes: "b c",
        has_nested_comments: true,
        has_lifetimes: true,
        has_macros: true,
        ..BASE
    },
    Language {
        names: &[
            "c",
            "h",
            "cpp",
            "c++",
            "cc",
            "cxx",
            "hpp",
            "objc",
            "objective-c",
            "objectivec",
            "objective-c++",
            "objcpp",
            "m",
            "mm",
            "arduino",
        ],
        keywords: "alignas alignof asm auto break case catch class concept const consteval constexpr \
            const_cast continue co_await co_return co_yield decltype default delete do dynamic_cast else enum \
            explicit export extern final for friend goto if inline mutable namespace new noexcept operator \
            override private protected public register reinterpret_cast requires restrict return sizeof static \
            static_assert static_cast struct switch template this thread_local throw try typedef typeid \
            typename union using virtual volatile while",
        types: "bool char char8_t char16_t char32_t double float id int int8_t int16_t int32_t int64_t long \
            ptrdiff_t short signed size_t ssize_t string uint8_t uint16_t uint32_t uint64_t uintptr_t \
            unsigned void wchar_t",
        constants: "true false NULL nullptr nil YES NO",
        string_prefixes: "L u U u8",
        attributes: "@",
        quotes: &[pair("R\"(", ")\""), quote("\""), quote("'")],
        has_directives: true,
        ..BASE
    },
    Language {
        names: &["csharp", "cs", "c#"],
        keywords: "abstract as async await base break case catch checked class const continue default delegate \
            do else enum event explicit extern finally fixed for foreach get goto if implicit in init interface \
            internal is lock namespace new operator out override params partial private protected public \
            readonly record ref required return sealed set sizeof stackalloc static struct switch this throw \
            try typeof unchecked unsafe using var virtual volatile when where while with yield",
        types: "bool byte char decimal double dynamic float int long nint nuint object sbyte short string uint \
            ulong ushort void",
        quotes: &[pair("@\"", "\""), long("\"\"\""), quote("\""), quote("'")],
        has_directives: true,
        ..BASE
    },
    Language {
        names: &["java"],
        keywords: "abstract assert break case catch class const continue default do else enum extends final \
            finally for goto if implements import instanceof interface native new non-sealed package permits \
            private protected public record return sealed static strictfp super switch synchronized this throw \
            throws transient try var volatile while yield",
        types: "boolean byte char double float int long short void",
        quotes: TRIPLE_QUOTES,
        attributes: "@",
        ..BASE
    },
    Language {
        names: &["kotlin", "kt", "kts"],
        keywords: "abstract actual annotation as break by catch class companion const constructor continue \
            crossinline data do else enum expect external final finally for fun get if import in infix init \
            inline inner interface internal is lateinit noinline object open operator out override package \
            private protected public reified return sealed set super suspend tailrec this throw try typealias \
            val var vararg when where while",
        quotes: &[with("${", plain("\"\"\"")), with("${", quote("\"")), quote("'")],
        attributes: "@",
        has_nested_comments: true,
        ..BASE
    },
    Language {
        names: &["swift"],
        keywords: "actor any as associatedtype async await break case catch class continue convenience default \
            defer deinit didSet do dynamic else enum extension fallthrough fileprivate final for func get guard \
            if import in indirect infix init inout internal is isolated lazy let mutating nonisolated \
            nonmutating open operator optional override postfix precedencegroup prefix private protocol public \
            repeat required rethrows return self set some static struct subscript super switch throw throws try \
            typealias unowned var weak where while willSet",
        types: "Self",
        constants: "true false nil",
        quotes: &[raw("#\"", "\"#"), long("\"\"\""), quote("\"")],
        attributes: "@",
        has_nested_comments: true,
        ..BASE
    },
    Language {
        names: &["go", "golang"],
        keywords: "break case chan const continue default defer else fallthrough for func go goto if import \
            interface map package range return select struct switch type var",
        types: "any bool byte comparable complex64 complex128 error float32 float64 int int8 int16 int32 int64 \
            rune string uint uint8 uint16 uint32 uint64 uintptr",
        constants: "true false nil iota",
        quotes: &[quote("\""), quote("'"), plain("`")],
        ..BASE
    },
    Language {
        names: &["javascript", "js", "jsx", "mjs", "cjs", "node"],
        keywords: "as async await break case catch class const continue debugger default delete do else export \
            extends finally for from function get if import in instanceof let new of return set static super \
            switch this throw try typeof var void while with yield",
        ..SCRIPT
    },
    Language {
        names: &["typescript", "ts", "tsx", "mts", "cts"],
        keywords: "abstract as asserts async await break case catch class const continue debugger declare \
            default delete do else enum export extends finally for from function get if implements import in \
            infer instanceof interface is keyof let namespace new of out override private protected public \
            readonly return satisfies set static super switch this throw try type typeof var void while with \
            yield",
        types: "any bigint boolean never number object string symbol unknown",
        ..SCRIPT
    },
    Language {
        names: &["python", "py", "python3", "pyi"],
        keywords: "and as assert async await break case class continue def del elif else except finally for \
            from global if import in is lambda nonlocal not or pass raise return self try while with \
            yield",
        types: "bool bytes dict float frozenset int list object set str tuple type",
        constants: "True False None",
        quotes: &[long("\"\"\""), long("'''"), quote("\""), quote("'")],
        string_prefixes: "b f r u t br fr rb rf",
        attributes: "@",
        ..HASH
    },
    Language {
        names: &["ruby", "rb"],
        keywords: "alias and attr_accessor attr_reader attr_writer begin break case class def defined? do else \
            elsif end ensure extend for if in include module next not or prepend private protected public \
            raise redo require require_relative rescue retry return self super then undef unless until when \
            while yield",
        constants: "true false nil",
        quotes: &[with("#{", quote("\"")), quote("'")],
        block_comment: Some(("=begin", "=end")),
        heredoc: "<<",
        variables: "$",
        attributes: "@",
        has_spaced_comments: true,
        ..HASH
    },
    Language {
        names: &["php"],
        keywords: "abstract and array as break callable case catch class clone const continue declare default \
            do echo else elseif enum extends final finally fn for foreach function global goto if implements \
            include include_once instanceof insteadof interface isset list match namespace new or print private \
            protected public readonly require require_once return static switch throw trait try unset use var \
            while xor yield",
        types: "bool float int iterable mixed never object self string void",
        line_comments: &["//", "# "],
        quotes: COMMON_QUOTES,
        heredoc: "<<<",
        variables: "$",
        ..BASE
    },
    Language {
        names: &["lua", "luau"],
        keywords: "and break do else elseif end for function goto if in local not or repeat return then until \
            while",
        constants: "true false nil",
        line_comments: &["--"],
        block_comment: Some(("--[[", "]]")),
        quotes: &[quote("\""), quote("'"), pair("[[", "]]")],
        ..BASE
    },
    Language {
        names: &["dart"],
        keywords: "abstract as assert async await base break case catch class const continue covariant default \
            deferred do else enum export extends extension external factory final finally for get hide if \
            implements import in interface is late library mixin new on operator part required rethrow return \
            sealed set show static super switch sync this throw try typedef var when while with yield",
        types: "bool double dynamic int num void",
        quotes: &[
            raw("r'", "'"),
            raw("r\"", "\""),
            with("${", long("\"\"\"")),
            with("${", long("'''")),
            with("${", quote("\"")),
            with("${", quote("'")),
        ],
        attributes: "@",
        ..BASE
    },
    Language {
        names: &["scala", "sc"],
        keywords: "abstract case catch class def derives do else end enum export extends extension final \
            finally for given if implicit import infix inline lazy match new object opaque open override \
            package private protected return sealed super then this throw trait try type using val var while \
            with yield",
        quotes: TRIPLE_QUOTES,
        attributes: "@",
        has_nested_comments: true,
        ..BASE
    },
    Language {
        names: &["zig"],
        keywords: "align allowzero and anyframe anytype asm async await break callconv catch comptime const \
            continue defer else enum errdefer error export extern fn for if inline linksection noalias \
            nosuspend opaque or orelse packed pub resume return struct suspend switch test threadlocal try \
            union unreachable usingnamespace var volatile while",
        types: "anyerror anyopaque bool f16 f32 f64 f80 f128 i8 i16 i32 i64 i128 isize noreturn type u8 u16 \
            u32 u64 u128 usize void",
        constants: "true false null undefined",
        block_comment: None,
        attributes: "@",
        ..BASE
    },
    Language {
        names: &["haskell", "hs"],
        keywords: "case class data default deriving do else forall foreign if import in infix infixl infixr \
            instance let module newtype of qualified then type where",
        constants: "True False",
        line_comments: &["--"],
        block_comment: Some(("{-", "-}")),
        quotes: &[quote("\"")],
        word_marks: "'",
        has_nested_comments: true,
        ..BASE
    },
    Language {
        names: &["elixir", "ex", "exs"],
        keywords: "after alias and case catch cond def defdelegate defexception defimpl defmacro defmodule defp \
            defprotocol defstruct do else end fn for if import in not or quote raise receive require rescue \
            super throw try unless unquote use when with",
        constants: "true false nil",
        quotes: &[with("#{", long("\"\"\"")), with("#{", quote("\"")), quote("'")],
        attributes: "@",
        ..HASH
    },
    Language {
        names: &["bash", "sh", "shell", "zsh", "fish", "ksh", "shellscript"],
        ..SHELL
    },
    Language {
        names: &["console", "shell-session", "shellsession", "terminal"],
        has_prompt: true,
        ..SHELL
    },
    Language {
        names: &["powershell", "ps1", "pwsh"],
        keywords: "begin break catch class continue do else elseif end enum exit filter finally for foreach \
            function if in param process return switch throw trap try until using while",
        block_comment: Some(("<#", "#>")),
        quotes: &[pair("@'", "'@"), pair("@\"", "\"@"), long("\""), plain("'")],
        escape: '`',
        word_marks: "-",
        variables: "$",
        ignores_case: true,
        has_capital_types: false,
        ..HASH
    },
    Language {
        names: &[
            "sql",
            "mysql",
            "postgres",
            "postgresql",
            "psql",
            "sqlite",
            "plsql",
            "tsql",
        ],
        keywords: "add all alter and any as asc begin between by cascade case check column commit constraint \
            create cross database default delete desc distinct drop else end except exists explain foreign from \
            full function grant group having if in index inner insert intersect into is join key left like \
            limit materialized not offset on or order outer over partition primary procedure recursive \
            references replace returning revoke right rollback select set table temporary then to transaction \
            trigger truncate union unique update using values view when where window with",
        types: "bigint bigserial blob boolean char date datetime decimal double float int integer interval json \
            jsonb numeric real serial smallint text time timestamp timestamptz uuid varchar",
        line_comments: &["--"],
        quotes: &[quote("'"), raw("\"", "\""), raw("`", "`")],
        ignores_case: true,
        has_capital_types: false,
        ..BASE
    },
    Language {
        names: &["json", "jsonc", "json5", "jsonl", "ndjson", "webmanifest"],
        keys: Keys::Quoted,
        has_capital_types: false,
        ..BASE
    },
    Language {
        names: &["yaml", "yml"],
        constants: "true false null yes no on off",
        quotes: &[quote("\""), raw("'", "'")],
        keys: Keys::Colon,
        word_marks: "-./",
        ..DATA
    },
    Language {
        names: &[
            "toml",
            "ini",
            "cfg",
            "conf",
            "properties",
            "env",
            "dotenv",
            "editorconfig",
            "gitconfig",
        ],
        line_comments: &["#", ";"],
        quotes: &[long("\"\"\""), plain("'''"), quote("\""), raw("'", "'")],
        keys: Keys::Equals,
        ..DATA
    },
    Language {
        names: &[
            "html", "htm", "xhtml", "xml", "svg", "vue", "svelte", "plist", "rss", "xsd", "xsl",
        ],
        grammar: Grammar::Markup,
        ..BASE
    },
    Language {
        names: &["css"],
        line_comments: &[],
        keys: Keys::Style,
        word_marks: "-",
        attributes: "@",
        has_capital_types: false,
        ..BASE
    },
    Language {
        names: &["scss", "sass", "less"],
        keys: Keys::Style,
        word_marks: "-",
        variables: "$",
        attributes: "@",
        has_capital_types: false,
        ..BASE
    },
    Language {
        names: &["diff", "patch"],
        grammar: Grammar::Diff,
        ..BASE
    },
    Language {
        names: &["dockerfile", "docker", "containerfile"],
        keywords: "ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL MAINTAINER ONBUILD RUN \
            SHELL STOPSIGNAL USER VOLUME WORKDIR",
        quotes: SHELL_QUOTES,
        has_bare_escapes: true,
        heredoc: "<<",
        word_marks: "-",
        variables: "$",
        ..DATA
    },
    Language {
        names: &["makefile", "make", "mk"],
        keywords: "define else endef endif export ifdef ifeq ifndef ifneq include override unexport vpath",
        constants: "",
        keys: Keys::Targets,
        word_marks: "-",
        variables: "$",
        ..DATA
    },
    Language {
        names: &["r"],
        keywords: "break else for function if in library next repeat return source while",
        constants: "TRUE FALSE NULL NA NaN Inf",
        quotes: COMMON_QUOTES,
        word_marks: ".",
        has_capital_types: false,
        ..HASH
    },
    Language {
        names: &["graphql", "gql"],
        keywords: "directive enum extend fragment implements input interface mutation on query scalar schema \
            subscription type union",
        types: "Boolean Float ID Int String",
        quotes: &[long("\"\"\""), quote("\"")],
        variables: "$",
        attributes: "@",
        ..HASH
    },
    Language {
        names: &["protobuf", "proto"],
        keywords: "enum extend extensions import message oneof option optional package public repeated required \
            reserved returns rpc service stream syntax to",
        types: "bool bytes double fixed32 fixed64 float int32 int64 map sfixed32 sfixed64 sint32 sint64 string \
            uint32 uint64",
        ..BASE
    },
];
