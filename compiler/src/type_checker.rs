//! Resolves names and checks types, results and the ends of functions.

mod expressions;
mod statements;

use crate::diagnostics::{Diagnostic, DiagnosticCode, Related};
use crate::source::{SourceRange, SourceSet};
use crate::syntax_tree::{self, TypeName, TypeNameKind};
use crate::typed_tree::{Body, Function, Program, Test, Variable, VariableIndex};
use crate::values::ValueType;
use std::collections::{HashMap, HashSet};

/// How many further uses of an unknown name a diagnostic lists.
const SHOWN_FURTHER_USES: usize = 10;

/// Gives a program only when nothing has been reported, by the parser or here.
pub fn check(
    sources: &SourceSet,
    program: &syntax_tree::Program,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Program> {
    let mut checker = TypeChecker {
        sources,
        refused_names: &program.refused_names,
        signatures: Vec::new(),
        function_indexes: HashMap::new(),
        reported_functions: HashMap::new(),
        reported_types: HashMap::new(),
        diagnostics,
    };
    checker.collect_signatures(&program.functions);
    let functions = program
        .functions
        .iter()
        .enumerate()
        .map(|(index, function)| checker.check_function(index, function))
        .collect();
    let tests = checker.check_tests(&program.tests);
    diagnostics
        .is_empty()
        .then_some(Program { functions, tests })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResultType {
    Value(ValueType),
    Nothing,
    /// Already reported.
    Invalid,
}

struct Signature {
    name_range: SourceRange,
    /// `None` stands for a type that is already reported.
    parameters: Vec<Option<ValueType>>,
    knows_parameters: bool,
    result: ResultType,
}

struct TypeChecker<'program> {
    sources: &'program SourceSet,
    refused_names: &'program HashSet<String>,
    signatures: Vec<Signature>,
    function_indexes: HashMap<&'program str, usize>,
    /// The diagnostics of unknown names, to which further uses are added.
    reported_functions: HashMap<String, usize>,
    reported_types: HashMap<String, usize>,
    diagnostics: &'program mut Vec<Diagnostic>,
}

impl<'program> TypeChecker<'program> {
    fn collect_signatures(&mut self, functions: &'program [syntax_tree::Function]) {
        for (index, function) in functions.iter().enumerate() {
            let result = match &function.result.kind {
                TypeNameKind::Void => ResultType::Nothing,
                _ => self
                    .value_type(&function.result, "the result of a function")
                    .map_or(ResultType::Invalid, ResultType::Value),
            };
            let parameters = function
                .parameters
                .iter()
                .map(|parameter| self.value_type(&parameter.type_name, "a parameter"))
                .collect();
            self.signatures.push(Signature {
                name_range: function.name.range,
                parameters,
                knows_parameters: function.knows_parameters,
                result,
            });
            match self.function_indexes.get(function.name.text.as_str()) {
                Some(first) => {
                    let first_range = self.signatures[*first].name_range;
                    self.report_name_already_used(&function.name, first_range);
                }
                None => {
                    self.function_indexes.insert(&function.name.text, index);
                }
            }
        }
    }

    fn report_name_already_used(&mut self, name: &syntax_tree::Name, first: SourceRange) {
        self.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::NameAlreadyUsed,
                name.range,
                format!("the name `{}` is already used", name.text),
                "a name means one thing in its scope: there is no overloading and no shadowing",
            )
            .with_related(first, "it is declared here"),
        );
    }

    /// The type of a value, or `None` when the name of the type is refused.
    fn value_type(&mut self, type_name: &TypeName, user: &str) -> Option<ValueType> {
        let range = type_name.range;
        match &type_name.kind {
            TypeNameKind::Value(value_type) => Some(*value_type),
            TypeNameKind::Invalid => None,
            TypeNameKind::Void => {
                self.diagnostics.push(Diagnostic::new(
                    DiagnosticCode::NoValue,
                    range,
                    "`void` is not the type of a value",
                    "only the result of a function can be `void`",
                ));
                None
            }
            TypeNameKind::Auto => {
                self.diagnostics.push(Diagnostic::new(
                    DiagnosticCode::AutoOutsideLocal,
                    range,
                    format!("the type of {user} cannot be `auto`"),
                    "a signature says all its types; `auto` works for local variables only",
                ));
                None
            }
            TypeNameKind::Unknown(name) => {
                if self.refused_names.contains(name) {
                    return None;
                }
                if let Some(diagnostic) = self.reported_types.get(name) {
                    self.add_further_use(*diagnostic, range);
                } else {
                    self.reported_types
                        .insert(name.clone(), self.diagnostics.len());
                    self.diagnostics.push(Diagnostic::new(
                        DiagnosticCode::UnknownType,
                        range,
                        format!("unknown type `{name}`"),
                        "the types are `bool`, `int`, `byte` and `float`",
                    ));
                }
                None
            }
        }
    }

    /// The diagnostic stays at the first use in the source; signatures are checked before bodies.
    fn add_further_use(&mut self, diagnostic: usize, range: SourceRange) {
        let diagnostic = &mut self.diagnostics[diagnostic];
        let first = diagnostic.range.min(range);
        let further = diagnostic.range.max(range);
        diagnostic.range = first;
        if diagnostic.related.len() < SHOWN_FURTHER_USES {
            diagnostic.related.push(Related {
                message: "also used here".to_string(),
                range: further,
            });
        } else if let Some(last) = diagnostic.related.last_mut() {
            last.message = "also used here and further below".to_string();
        }
    }

    fn check_function(&mut self, index: usize, function: &syntax_tree::Function) -> Function {
        let result = self.signatures[index].result;
        let mut checker = BodyChecker::new(self, &function.body, result);
        for (position, parameter) in function.parameters.iter().enumerate() {
            let value_type = checker.program.signatures[index].parameters[position];
            let mutability = if parameter.is_mutable {
                Mutability::Mutable
            } else {
                Mutability::Parameter
            };
            checker.declare(&parameter.name, value_type, mutability);
        }
        let body = checker.check_body(&function.body, Some(&function.name.text));
        Function {
            name: function.name.text.clone(),
            parameter_count: function.parameters.len(),
            result: match result {
                ResultType::Value(value_type) => Some(value_type),
                ResultType::Nothing | ResultType::Invalid => None,
            },
            body,
        }
    }

    fn check_tests(&mut self, tests: &[syntax_tree::Test]) -> Vec<Test> {
        let mut name_ranges: HashMap<&str, SourceRange> = HashMap::new();
        let mut checked = Vec::new();
        for test in tests {
            if let Some(first) = name_ranges.get(test.name.as_str()) {
                self.diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::TestNameAlreadyUsed,
                        test.name_range,
                        format!("there is already a test \"{}\"", test.name),
                        "the name of a test is unique in the program, so a result names one test",
                    )
                    .with_related(*first, "it is declared here"),
                );
            } else {
                name_ranges.insert(&test.name, test.name_range);
            }
            let checker = BodyChecker::new(self, &test.body, ResultType::Nothing);
            checked.push(Test {
                name: test.name.clone(),
                name_range: test.name_range,
                body: checker.check_body(&test.body, None),
            });
        }
        checked
    }
}

#[derive(Clone, Copy)]
enum Mutability {
    Mutable,
    /// `mut` in front of the type would make the variable mutable.
    Immutable {
        type_range: SourceRange,
    },
    Parameter,
}

struct VariableState {
    name: String,
    name_range: SourceRange,
    value_type: Option<ValueType>,
    mutability: Mutability,
    is_change_reported: bool,
}

struct BodyChecker<'checker, 'program> {
    program: &'checker mut TypeChecker<'program>,
    skipped_names: &'checker HashSet<String>,
    result: ResultType,
    variables: Vec<VariableState>,
    /// The visible variables, and for each open block the names it has added, with the variable
    /// that had the name before.
    visible: HashMap<String, usize>,
    scopes: Vec<Vec<(String, Option<usize>)>>,
    /// For each open loop, whether a `break` leaves it.
    loops: Vec<bool>,
    /// A block ends with a value that nobody uses, most likely because `return` is missing.
    lacks_return_word: bool,
    reported_names: HashMap<String, usize>,
}

impl<'checker, 'program> BodyChecker<'checker, 'program> {
    fn new(
        program: &'checker mut TypeChecker<'program>,
        body: &'checker syntax_tree::Body,
        result: ResultType,
    ) -> Self {
        Self {
            program,
            skipped_names: &body.skipped_names,
            result,
            variables: Vec::new(),
            visible: HashMap::new(),
            scopes: vec![Vec::new()],
            loops: Vec::new(),
            lacks_return_word: false,
            reported_names: HashMap::new(),
        }
    }

    /// `name` is the function whose result the body has to return.
    fn check_body(mut self, body: &syntax_tree::Body, name: Option<&str>) -> Body {
        let block = self.check_block(&body.block);
        if let (ResultType::Value(value_type), Some(name)) = (self.result, name)
            && block.can_end
            && !body.may_have_skipped_return
            && !self.lacks_return_word
        {
            let end = body.block.range.end;
            let closing_brace = SourceRange {
                start: end - 1,
                ..body.block.range
            };
            self.report(
                DiagnosticCode::MissingReturn,
                closing_brace,
                format!("`{name}` can end without its result"),
                format!(
                    "every path through the function has to return a value of type `{value_type}`"
                ),
            );
        }
        Body {
            // A variable without a type has a diagnostic, so its program is never used.
            variables: self
                .variables
                .into_iter()
                .map(|variable| Variable {
                    name: variable.name,
                    value_type: variable.value_type.unwrap_or(ValueType::Int),
                })
                .collect(),
            statements: block.statements,
            range: body.block.range,
        }
    }

    fn report(
        &mut self,
        code: DiagnosticCode,
        range: SourceRange,
        message: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.program
            .diagnostics
            .push(Diagnostic::new(code, range, message, reason));
    }

    fn declare(
        &mut self,
        name: &syntax_tree::Name,
        value_type: Option<ValueType>,
        mutability: Mutability,
    ) -> VariableIndex {
        let index = self.variables.len();
        self.variables.push(VariableState {
            name: name.text.clone(),
            name_range: name.range,
            value_type,
            mutability,
            is_change_reported: false,
        });
        if let Some(first) = self.visible.get(&name.text) {
            let first_range = self.variables[*first].name_range;
            self.program.report_name_already_used(name, first_range);
        } else if let Some(function) = self.program.function_indexes.get(name.text.as_str()) {
            let first_range = self.program.signatures[*function].name_range;
            self.program.report_name_already_used(name, first_range);
        }
        // Also a refused name means the newer variable, because that is what the code behind it uses.
        let previous = self.visible.insert(name.text.clone(), index);
        if let Some(scope) = self.scopes.last_mut() {
            scope.push((name.text.clone(), previous));
        }
        VariableIndex(index)
    }

    fn open_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    fn close_scope(&mut self) {
        for (name, previous) in self.scopes.pop().unwrap_or_default().into_iter().rev() {
            match previous {
                Some(previous) => self.visible.insert(name, previous),
                None => self.visible.remove(&name),
            };
        }
    }

    /// Finds a variable. An unknown name is reported once for the whole body.
    fn find_variable(&mut self, name: &str, range: SourceRange) -> Option<VariableIndex> {
        if let Some(index) = self.visible.get(name) {
            return Some(VariableIndex(*index));
        }
        if self.is_refused(name) {
            return None;
        }
        if let Some(diagnostic) = self.reported_names.get(name) {
            self.program.add_further_use(*diagnostic, range);
            return None;
        }
        self.reported_names
            .insert(name.to_string(), self.program.diagnostics.len());
        if self.program.function_indexes.contains_key(name) {
            self.report(
                DiagnosticCode::UnknownName,
                range,
                format!("`{name}` is a function, not a variable"),
                "a function is called with parentheses; it is not a value",
            );
        } else {
            self.report(
                DiagnosticCode::UnknownName,
                range,
                format!("unknown variable `{name}`"),
                "a variable is known from its declaration to the end of its block",
            );
        }
        None
    }

    fn is_refused(&self, name: &str) -> bool {
        self.skipped_names.contains(name) || self.program.refused_names.contains(name)
    }
}
