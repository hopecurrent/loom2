// The shape of a draft: one file of weavecode (decision 0022), as the loom
// reads it today. A mirror of the reader, not a second authority: when this
// file and the Rust disagree, the Rust is right and this file is the bug.
//
// The reader is crates/engine/src/define/document.rs, its expressions
// crates/core/src/expr.rs, and the checks a draft must pass before a loom
// is built crates/engine/src/define.rs (`faults`) and
// crates/engine/src/construct.rs (`Loom::new`). The fixtures in
// cue/testdata are read by both, so the two cannot drift unseen.
//
//   cue vet -d '#Draft'       cue/ examples/intake/intake.json
//   cue vet -d '#StrictDraft' cue/ examples/intake/intake.json
//
// Or cue/check, which picks the definition for each file.
package stoe

import (
	"list"
	"strings"
	"struct"
)

// #Name is a state's name: any string but the empty one, which the loom
// refuses as an empty `from` or `to`.
#Name: string & !=""

// #Duration is a length of time: a whole number and ms, s, m, h or d, as
// in "10m" (read_duration).
#Duration: =~"^[0-9]+(ms|s|m|h|d)$"

// #Line is a state's command: a string, the line to run, or a list, the
// program and each argument, never empty (decision 0020, point 7).
#Line: string | [string, ...string]

// #Draft is a draft as the loom reads it.
#Draft: {
	// The weavecode version, required; only 1 is read (decision 0025, point 12).
	weavecode!: 1
	// LOOM-start. The state a record that comes in is placed in.
	start!: #Name
	// Each state, its command and its ways out. A state that a way out
	// goes to is a state of the loom even when it is not written here.
	state: [#Name]: #State

	// `loom`, `entries` and `states` were read before decision 0020: the
	// draft is closed, so each is refused as a field not allowed.

	// Each state's command, as the verbs it is written under.
	_cmds: {for s, body in state {(s): [for k in _verbs if body[k] != _|_ {k}]}}

	// Each state's ways out, in the order written, with what each check
	// needs.
	_rows: {
		for s, body in state {
			(s): [for w in (*body.move | []) {
				exited:  *[for k in ["completed", "failed"] if w[k] != _|_ {k}][0] | ""
				to:      *[for k in ["go", "otherwise", "completed", "failed"] if w[k] != _|_ {w[k]}][0] | ""
				guarded: w.when != _|_
				after:   w.after != _|_
				always:  exited == "" && !guarded && !after
			}]
		}
	}

	_targets: [for _, rows in _rows for w in rows {w.to}]

	// The checks the loom makes before it is built (LOOM-construct),
	// worded as it words them.
	_faults: [
		if len(_targets) == 0 {"the table has no rows: no state has a way out"},
		for s, cmds in _cmds if len(cmds) > 1 {
			"state \"\(s)\": `\(cmds[0])` and `\(cmds[1])`: a state has at most one command, under one of `run`, `take` and `query`"
		},
		// UnknownStart.
		if state[start] == _|_ && !list.Contains(_targets, start) {
			"the start \"\(start)\" is not a state the loom has"
		},
		// DeadWayOut: written after a way out of its state with no condition.
		for s, rows in _rows for i, w in rows
		if w.exited == "" && len([for e in list.Slice(rows, 0, i) if e.always {e}]) > 0 {
			"state \"\(s)\": the way out to \"\(w.to)\" can never be taken, it is written after a way out with no condition"
		},
		// NoCommand.
		for s, rows in _rows for w in rows if w.exited != "" && len(_cmds[s]) == 0 {
			"state \"\(s)\": a way out to \"\(w.to)\" is after a command, and the state has none"
		},
		// DeadAfterCommand: written after one of the same ending with no
		// condition.
		for s, rows in _rows for i, w in rows
		if w.exited != "" && len(_cmds[s]) > 0
		if len([for e in list.Slice(rows, 0, i) if e.exited == w.exited && !e.guarded {e}]) > 0 {
			"state \"\(s)\": the \(w.exited) way out to \"\(w.to)\" can never be taken: it is written after one with no condition"
		},
		// BesideCommand: only completed, failed and after leave a state with a
		// command.
		for s, rows in _rows for w in rows if w.exited == "" && len(_cmds[s]) > 0 && !w.after {
			"state \"\(s)\" has a command, and its way out to \"\(w.to)\" is not after it: only completed, failed and after may leave a state with a command"
		},
	]
	// `start != ""` holds only once a draft is read: the definition on its
	// own, with no states, is not a draft with no rows.
	if len(_faults) > 0 && start != "" {
		error(strings.Join(_faults, "\n"))
	}

	// Set by #StrictDraft.
	_strict: *false | bool
	_named: [for s, _ in state {s}]
	_typos: [
		if _strict for s, rows in _rows for w in rows if !list.Contains(_named, w.to) {
			"state \"\(s)\": the way out to \"\(w.to)\" goes to a state not written under `state`"
		},
		if _strict if !list.Contains(_named, start) {
			"the start \"\(start)\" is not written under `state`"
		},
	]
	if len(_typos) > 0 && start != "" {
		error(strings.Join(_typos, "\n"))
	}
}

// #StrictDraft is a #Draft that also says no to what the loom accepts but
// is most likely a typo: a way out to a state the draft never writes under
// `state`. The loom makes such a state, with no way out, and a record that
// reaches it waits there for ever. Not a rule of the loom; ask for it.
#StrictDraft: #Draft & {_strict: true}

_verbs: ["run", "take", "query"]

// #State is one state: at most one command, under its verb, and its ways
// out, a list under `move`, top rung first.
#State: close({
	run?:   #Line
	take?:  #Line
	query?: #Line
	move?: [...#Way]
})

// #Way is one way out (decision 0021). Exactly one of `go`, `otherwise`,
// `completed` and `failed` says where it goes; `go` may have `when` or
// `after` beside it, `completed` and `failed` may have `when`.
#Way: #Go | #Otherwise | #Completed | #Failed

#Go: close({
	go:     #Name
	when?:  #Expr
	after?: #Duration
	// Not both: a way out has at most one condition.
	if when != _|_ if after != _|_ {
		error("a way out to \"\(go)\" has more than one condition: `when` or `after`, not both")
	}
})

#Otherwise: close({otherwise: #Name})

#Completed: close({completed: #Name, when?: #Expr})

#Failed: close({failed: #Name, when?: #Expr})

// #Expr is a condition (LOOM-guard): an object with exactly one key.
#Expr: #Field | #Query | #Compare | #All | #Any | #Not

#Field: close({field: string})

// LOOM-query. What a `query` brought back.
#Query: close({query: string})

#All: close({all: [...#Expr]})

#Any: close({any: [...#Expr]})

#Not: close({not: #Expr})

// A comparison takes a field's name, then a value (decision 0020).
#Compare: close({eq: #Sides}) | close({ne: #Sides}) |
	close({lt: #Sides}) | close({le: #Sides}) |
	close({gt: #Sides}) | close({ge: #Sides})

#Sides: [#Left, #Right]

// On the left a string is the record's field of that name.
#Left: string | #Expr

// On the right anything is a value written as itself, except an object
// whose one key is `field` or `query`, which is that block, and one whose
// one key is `value`, which is not read.
#Right: null | bool | number | string | [...] | #Field | #Query |
	(struct.MinFields(2) & {...}) |
	(struct.MaxFields(1) & {field?: _|_, query?: _|_, value?: _|_, ...})
