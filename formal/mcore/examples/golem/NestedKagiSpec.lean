import Mimoid.Lib
/-!
# What `shortKagi` of `Golem.Layout.NestedKagi` computes

The model follows the comment of the function in golem:

> Whether each character of a sequence is set in its short glyph, read from the front with a stack
> of the opening brackets (root ADR 0632): an opening bracket is short when the stack is not
> empty, and is pushed; a closing bracket pops the stack only when its top is its pair, and is
> short when the stack left is not empty; any other closing bracket is not short and leaves the
> stack. No other character is short, nor moves the stack.
-/
namespace NestedKagiSpec
open Mimoid

/-- The opening bracket of a closing bracket. -/
def pair : Char → Option Char
  | '」' => some '「'
  | '』' => some '『'
  | _ => none

/-- The stack after the character `c`, and whether `c` is short. -/
def step (stack : List Char) (c : Char) : List Char × Bool :=
  if c = '「' ∨ c = '『' then (c :: stack, !stack.isEmpty)
  else match pair c, stack with
    | some opening, top :: rest =>
      if top = opening then (rest, !rest.isEmpty) else (stack, false)
    | _, _ => (stack, false)

/-- Whether each character is short, from the stack `stack`. -/
def shortFrom (stack : List Char) : List Char → List Bool
  | [] => []
  | c :: cs => (step stack c).2 :: shortFrom (step stack c).1 cs

/-- The model of `shortKagi`. -/
def shortKagi (cs : List Char) : List Bool := shortFrom [] cs

/-- `f` stops with a function, which stops for every finite sequence of characters `cs`, with a
value that meets `Q cs`. golem defines `shortKagi` without a parameter, so the program first calls
it with no argument. -/
def GivesFunction (P : Program) (f : FnName) (Q : List Char → Val → Prop) : Prop :=
  Computes P f (fun args (_ : Unit) => args = [])
    (fun _ r => ∀ v cs, IsList P (IsChar P) v cs → ApplyStops P r [v] (Q cs))

/-- The function gives the list of the model. -/
def ShortKagi (P : Program) (f : FnName) : Prop :=
  GivesFunction P f fun cs r => IsList P (IsBool P) r (shortKagi cs)

/-- The output is as long as the input, and only a kagi bracket is short. -/
def OnlyKagi (P : Program) (f : FnName) : Prop :=
  GivesFunction P f fun cs r => ∃ bs, IsList P (IsBool P) r bs ∧ bs.length = cs.length ∧
    ∀ p ∈ cs.zip bs, p.2 = true → p.1 ∈ ['「', '」', '『', '』']

end NestedKagiSpec
