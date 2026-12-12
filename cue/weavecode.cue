// The shape of a weave: one file of weavecode (decision 0022), as the stol
// reads it today. A mirror of the reader, not a second authority: when this
// file and the Rust disagree, the Rust is right and this file is the bug.
//
// The reader is crates/engine/src/define/document.rs, its expressions
// crates/core/src/expr.rs, and the checks a weave must pass before a stol
// is built crates/engine/src/define.rs (`faults`) and
// crates/engine/src/construct.rs (`Stol::new`). The fixtures in
// cue/testdata are read by both, so the two cannot drift unseen.
//
//   cue vet -d '#Weave'       cue/ examples/intake/intake.stol.json
//   cue vet -d '#StrictWeave' cue/ examples/intake/intake.stol.json
//
// Or cue/check, which picks the weave for each file.
package stol

import (
	"list"
	"strings"
	"struct"
)

// #Name is a state's name: any string but the empty one, which the stol
// refuses as an empty `from` or `to`.
#Name: string & !=""

// #Duration is a length of time: a whole number and ms, s, m, h or d, as
// in "10m" (read_duration).
#Duration: =~"^[0-9]+(ms|s|m|h|d)$"

// #Line is a state's command: a string, the line to run, or a list, the
// program and each argument, never empty (decision 0020, point 7).
#Line: string | [string, ...string]

// #Weave is a weave as the stol reads it.
#Weave: {
	// Where an editor finds this file's JSON Schema, set aside (decision 0032).
	"$schema"?: string
	// The weavecode version, required; only 0.1 is read (decision 0039, point 17).
	weavecode!: 0.1
	// STOL-start. The state a record that comes in is placed in.
	start!: #Name
	// Each name the weave may say, and the fields of the record it is said
	// with; `trace` the fields every one of the six carries (decision 0046).
	// `event`, which decision 0039 wrote here, is refused as a field not
	// allowed.
	says?: [#SayName]: [...string]
	// Each state, its command and its ways out. A state that a way out
	// goes to is a state of the stol even when it is not written here.
	// A state's name is any string but the empty one, held here by a
	// regular expression and not by #Name, so that the JSON Schema made
	// from this file (schema/make) keeps each state's shape: `cue def --out
	// jsonschema` drops a pattern that is a definition.
	state: [=~"[\\s\\S]"]: #State

	// `loom`, `entries` and `states` were read before decision 0020: the
	// weave is closed, so each is refused as a field not allowed.

	// Each state's command, as the verbs it is written under.
	_cmds: {for s, body in state {(s): [for k in _verbs if body[k] != _|_ {k}]}}

	// Each state's ways out, in the order written, with what each check
	// needs.
	_rows: {
		for s, body in state {
			(s): [for w in (*body.move | []) {
				exited:  *[for k in ["completed", "failed"] if w[k] != _|_ {k}][0] | ""
				say:     *w.say | ""
				to:      *[for k in ["go", "otherwise", "completed", "failed"] if w[k] != _|_ {w[k]}][0] | ""
				guarded: w.when != _|_
				after:   w.after != _|_
				always:  exited == "" && !guarded && !after
			}]
		}
	}

	_targets: [for _, rows in _rows for w in rows {w.to}]

	// Each name a way out says (decision 0046), read by #WeaveAndThreading.
	_said: [for _, rows in _rows for w in rows if w.say != "" {w.say}]

	_says: *says | {}

	// The checks the stol makes before it is built (STOL-construct),
	// worded as it words them.
	_faults: [
		if len(_targets) == 0 {"the table has no rows: no state has a way out"},
		for s, cmds in _cmds if len(cmds) > 1 {
			"state \"\(s)\": `\(cmds[0])` and `\(cmds[1])`: a state has at most one command, under one of `run`, `take` and `query`"
		},
		// UnknownStart.
		if state[start] == _|_ && !list.Contains(_targets, start) {
			"the start \"\(start)\" is not a state the stol has"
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
		// UnknownSay: a way out says `trace`, or a name `says` does not
		// define (decision 0046, point 5).
		for s, rows in _rows for w in rows if w.say == "trace" {
			"state \"\(s)\": the way out to \"\(w.to)\" says \"trace\", which the stol says itself; a way out says a name of its own, defined under `says`"
		},
		for s, rows in _rows for w in rows if w.say != "" && w.say != "trace" && _says[w.say] == _|_ {
			"state \"\(s)\": the way out to \"\(w.to)\" says \"\(w.say)\", which `says` does not define; define it at the top, as in \"says\": { \"\(w.say)\": [] }"
		},
	]
	// `start != ""` holds only once a weave is read: the weave on its
	// own, with no states, is not a weave with no rows.
	if len(_faults) > 0 && start != "" {
		error(strings.Join(_faults, "\n"))
	}

	// Set by #StrictWeave.
	_strict: *false | bool
	_named:  [for s, _ in state {s}]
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

// #StrictWeave is a #Weave that also says no to what the stol accepts but
// is most likely a typo: a way out to a state the weave never writes under
// `state`. The stol makes such a state, with no way out, and a record that
// reaches it waits there for ever. Not a rule of the stol; ask for it.
#StrictWeave: #Weave & {_strict: true}

_verbs: ["run", "take", "query"]

// #State is one state: at most one command, under its verb, and its ways
// out, a list under `move`, top rung first.
#State: close({
	// The state's command; the record is left as it was.
	run?: #Line
	// The state's command; the record is replaced by what it printed.
	take?: #Line
	// The state's command; the JSON it printed is for the ways out to read.
	query?: #Line
	// The ways out of the state, tried in the order written: the first open one is taken.
	move?: [...#Way]
})

// #Way is one way out (decision 0021). Exactly one of `go`, `otherwise`,
// `completed` and `failed` says where it goes; `go` may have `when` or
// `after` beside it, `completed` and `failed` may have `when`. Any may
// have `say` (decision 0046); `event`, which decision 0039 wrote here, is
// refused as a field not allowed.
#Way: #Go | #Otherwise | #Completed | #Failed

#Go: close({
	// The state the record goes to.
	go: #Name
	// The name the stol says when this way out is taken (decision 0046).
	say?: #SayName
	// The guard: the way out is open when it holds.
	when?: #Expr
	// The way out is open once the record has been in the state this long.
	after?: #Duration
	// Not both: a way out has at most one condition.
	if when != _|_ if after != _|_ {
		error("a way out to \"\(go)\" has more than one condition: `when` or `after`, not both")
	}
})

#Otherwise: close({
	// The state the record goes to when no way out above is open.
	otherwise: #Name
	// The name the stol says when this way out is taken (decision 0046).
	say?: #SayName
})

#Completed: close({
	// The state the record goes to when the command ended with status 0.
	completed: #Name
	// The guard: the way out is open when it holds.
	when?: #Expr
	// The name the stol says when this way out is taken (decision 0046).
	say?: #SayName
})

#Failed: close({
	// The state the record goes to when the command ended with any other status, a timeout included.
	failed: #Name
	// The guard: the way out is open when it holds.
	when?: #Expr
	// The name the stol says when this way out is taken (decision 0046).
	say?: #SayName
})

// #SayName is a name a weave may say (decision 0046, point 13): not empty,
// and with no `.`, so that it is never an event's `type`.
#SayName: =~"^[^.]+$"

// #Expr is a condition (STOL-guard): an object with exactly one key.
#Expr: #Field | #Query | #Compare | #All | #Any | #Not

#Field: close({
	// The value of the record's field of this name.
	field: string
})

// STOL-query. What a `query` brought back.
#Query: close({
	// The value of this name in what the state's query brought back.
	query: string
})

// `!`: written, if only as `[]`. CUE refuses `{}` without it too, as
// incomplete; with it, the JSON Schema made from this file says so.
#All: close({
	// Holds when every condition in the list holds.
	all!: [...#Expr]
})

#Any: close({
	// Holds when any condition in the list holds.
	any!: [...#Expr]
})

#Not: close({
	// Holds when the condition does not.
	not: #Expr
})

// A comparison takes a field's name, then a value (decision 0020).
#Compare: close({
	// Holds when the field's value equals the value.
	eq: #Sides
}) | close({
	// Holds when the field's value does not equal the value.
	ne: #Sides
}) | close({
	// Holds when the field's value is less than the value.
	lt: #Sides
}) | close({
	// Holds when the field's value is less than or equal to the value.
	le: #Sides
}) | close({
	// Holds when the field's value is greater than the value.
	gt: #Sides
}) | close({
	// Holds when the field's value is greater than or equal to the value.
	ge: #Sides
})

#Sides: [#Left, #Right]

// On the left a string is the record's field of that name.
#Left: string | #Expr

// On the right anything is a value written as itself, except an object
// whose one key is `field` or `query`, which is that block, and one whose
// one key is `value`, which is not read.
#Right: null | bool | number | string | [...] | #Field | #Query |
	(struct.MinFields(2) & {...}) |
	(struct.MaxFields(1) & {field?: _|_, query?: _|_, value?: _|_, ...})
