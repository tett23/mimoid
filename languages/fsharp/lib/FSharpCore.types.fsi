namespace global

// The types of library functions whose source in FSharpCore.fs does not give the type that
// F# gives (ADR 0303): sequences, maps and sets are lists there.

module Operators =
    val box : 'a -> obj
    val unbox : obj -> 'a
    val invalidArg : string -> string -> 'a
    val invalidOp : string -> 'a
    val failwith : string -> 'a
    val raise : exn -> 'a
    val using : 'a -> ('a -> 'b) -> 'b

module __Ref =
    val ref : 'a -> 'a ref
    val (!) : 'a ref -> 'a
    val (:=) : 'a ref -> 'a -> unit

module Primitives =
    val __mimoid_array_len : 'a array -> int
    val __mimoid_array_get : 'a array -> int -> 'a
    val __mimoid_array_set : 'a array -> int -> 'a -> unit
    val __mimoid_array_new : int -> 'a -> 'b array
    val __mimoid_char_to_int : char -> int
    val __mimoid_int_to_char : 'a -> char
    val __mimoid_char_to_str : 'a -> string
    val __mimoid_int_to_str : int -> string
    val __mimoid_str_at : string -> int -> int
    val __mimoid_str_concat : string -> string -> string
    val __mimoid_str_eq : 'a -> string -> bool
    val __mimoid_str_len : string -> int
    val __mimoid_str_sub : string -> int -> int -> string
    val __mimoid_throw : 'a -> 'b
    val __mimoid_exn : string -> string -> exn
    val __mimoid_dispose : 'a -> unit
    val __mimoid_cast : 'a -> 'b
    val __mimoid_kind : 'a -> int
    val __mimoid_seq : (unit -> 'b) -> seq<'a>
    val __mimoid_seq_empty : (unit -> 'b) -> seq<'a>
    val __mimoid_seq_set : (unit -> 'b) -> seq<'a>
    val __mimoid_seq_unknown : (unit -> 'b) -> 'c
    val __mimoid_seq_start : 'a -> 'b
    val __mimoid_no_sequence : unit -> 'a
    val __mimoid_ref_new : 'a -> 'a ref
    val __mimoid_ref_get : 'a ref -> 'a
    val __mimoid_ref_set : 'a ref -> 'a -> unit

module Option =
    val ofObj : 'a -> 'a option
    val toObj : 'a option -> 'a

module Array =
    val zeroCreate : int -> 'a array
    val create : int -> 'a -> 'a array
    val concat : seq<'a array> -> 'a array
    val toSeq : 'a array -> seq<'a>
    val ofSeq : seq<'a> -> 'a array

module String =
    val IsNullOrEmpty : string -> bool
    val IsNullOrWhiteSpace : string -> bool
    val concat : string -> seq<string> -> string
    val toSeq : string -> seq<char>
    val ofSeq : seq<char> -> string

module List =
    val concat : seq<'a list> -> 'a list
    val toSeq : 'a list -> seq<'a>
    val ofSeq : seq<'a> -> 'a list

module Seq =
    val empty : seq<'a>
    val isEmpty : seq<'a> -> bool
    val singleton : 'a -> seq<'a>
    val head : seq<'a> -> 'a
    val tryHead : seq<'a> -> 'a option
    val last : seq<'a> -> 'a
    val tryLast : seq<'a> -> 'a option
    val length : seq<'a> -> int
    val rev : seq<'a> -> seq<'a>
    val append : seq<'a> -> seq<'a> -> seq<'a>
    val concat : seq<'b> -> seq<'a>
    val map : ('a -> 'b) -> seq<'a> -> seq<'b>
    val mapi : (int -> 'a -> 'b) -> seq<'a> -> seq<'b>
    val map2 : ('a -> 'b -> 'c) -> seq<'a> -> seq<'b> -> seq<'c>
    val collect : ('a -> 'c) -> seq<'a> -> seq<'b>
    val filter : ('a -> bool) -> seq<'a> -> seq<'a>
    val choose : ('a -> 'b option) -> seq<'a> -> seq<'b>
    val fold : ('s -> 'a -> 's) -> 's -> seq<'a> -> 's
    val foldBack : ('a -> 's -> 's) -> seq<'a> -> 's -> 's
    val reduce : ('a -> 'a -> 'a) -> seq<'a> -> 'a
    val scan : ('s -> 'a -> 's) -> 's -> seq<'a> -> seq<'s>
    val iter : ('a -> unit) -> seq<'a> -> unit
    val iteri : (int -> 'a -> unit) -> seq<'a> -> unit
    val exists : ('a -> bool) -> seq<'a> -> bool
    val forall : ('a -> bool) -> seq<'a> -> bool
    val find : ('a -> bool) -> seq<'a> -> 'a
    val tryFind : ('a -> bool) -> seq<'a> -> 'a option
    val pick : ('a -> 'b option) -> seq<'a> -> 'b
    val tryPick : ('a -> 'b option) -> seq<'a> -> 'b option
    val contains : 'a -> seq<'a> -> bool
    val init : int -> (int -> 'a) -> seq<'a>
    val replicate : int -> 'a -> seq<'a>
    val ofList : 'a list -> seq<'a>
    val toList : seq<'a> -> 'a list
    val ofArray : 'a array -> seq<'a>
    val toArray : seq<'a> -> 'a array
    val initInfinite : (int -> 'a) -> seq<'a>
    val take : int -> seq<'a> -> seq<'a>
    val skip : int -> seq<'a> -> seq<'a>
    val truncate : int -> seq<'a> -> seq<'a>
    val takeWhile : ('a -> bool) -> seq<'a> -> seq<'a>
    val skipWhile : ('a -> bool) -> seq<'a> -> seq<'a>
    val pairwise : seq<'a> -> seq<'a * 'a>
    val windowed : int -> seq<'a> -> seq<'a array>
    val chunkBySize : int -> seq<'a> -> seq<'a array>
    val groupBy : ('a -> 'k) -> seq<'a> -> seq<'k * seq<'a>>
    val indexed : seq<'a> -> seq<int * 'a>
    val zip : seq<'a> -> seq<'b> -> seq<'a * 'b>
    val distinct : seq<'a> -> seq<'a>
    val distinctBy : ('a -> 'k) -> seq<'a> -> seq<'a>
    val sort : seq<'a> -> seq<'a>
    val sortBy : ('a -> 'k) -> seq<'a> -> seq<'a>
    val sortWith : ('a -> 'a -> int) -> seq<'a> -> seq<'a>
    val sum : seq<int> -> int
    val sumBy : ('a -> int) -> seq<'a> -> int
    val min : seq<'a> -> 'a
    val max : seq<'a> -> 'a
    val item : int -> seq<'a> -> 'a
    val tryItem : int -> seq<'a> -> 'a option
    val delay : (unit -> seq<'a>) -> seq<'a>
    val cache : seq<'a> -> seq<'a>
    val readonly : seq<'a> -> seq<'a>
    val cast : seq<'a> -> seq<'b>
    val unfold : ('s -> ('a * 's) option) -> 's -> seq<'a>

module Map =
    val empty : Map<'k, 'v>
    val isEmpty : Map<'k, 'v> -> bool
    val tryFind : 'k -> Map<'k, 'v> -> 'v option
    val find : 'k -> Map<'k, 'v> -> 'v
    val containsKey : 'k -> Map<'k, 'v> -> bool
    val remove : 'k -> Map<'k, 'v> -> Map<'k, 'v>
    val add : 'k -> 'v -> Map<'k, 'v> -> Map<'k, 'v>
    val change : 'k -> ('v option -> 'v option) -> Map<'k, 'v> -> Map<'k, 'v>
    val count : Map<'k, 'v> -> int
    val map : ('k -> 'v -> 'w) -> Map<'k, 'v> -> Map<'k, 'w>
    val filter : ('k -> 'v -> bool) -> Map<'k, 'v> -> Map<'k, 'v>
    val fold : ('s -> 'k -> 'v -> 's) -> 's -> Map<'k, 'v> -> 's
    val iter : ('k -> 'v -> unit) -> Map<'k, 'v> -> unit
    val exists : ('k -> 'v -> bool) -> Map<'k, 'v> -> bool
    val forall : ('k -> 'v -> bool) -> Map<'k, 'v> -> bool
    val tryPick : ('k -> 'v -> 'a option) -> Map<'k, 'v> -> 'a option
    val toList : Map<'k, 'v> -> ('k * 'v) list
    val ofList : ('k * 'v) list -> Map<'k, 'v>
    val toSeq : Map<'k, 'v> -> seq<'k * 'v>
    val ofSeq : seq<'k * 'v> -> Map<'k, 'v>
    val toArray : Map<'k, 'v> -> ('k * 'v) array
    val ofArray : ('k * 'v) array -> Map<'k, 'v>
    val keys : Map<'k, 'v> -> seq<'k>
    val values : Map<'k, 'v> -> seq<'v>

module Set =
    val empty : Set<'a>
    val isEmpty : Set<'a> -> bool
    val singleton : 'a -> Set<'a>
    val contains : 'a -> Set<'a> -> bool
    val add : 'a -> Set<'a> -> Set<'a>
    val remove : 'a -> Set<'a> -> Set<'a>
    val union : Set<'a> -> Set<'a> -> Set<'a>
    val unionMany : seq<Set<'a>> -> Set<'a>
    val intersect : Set<'a> -> Set<'a> -> Set<'a>
    val difference : Set<'a> -> Set<'a> -> Set<'a>
    val isSubset : Set<'a> -> Set<'a> -> bool
    val isSuperset : Set<'a> -> Set<'a> -> bool
    val count : Set<'a> -> int
    val map : ('a -> 'b) -> Set<'a> -> Set<'b>
    val filter : ('a -> bool) -> Set<'a> -> Set<'a>
    val fold : ('s -> 'a -> 's) -> 's -> Set<'a> -> 's
    val iter : ('a -> unit) -> Set<'a> -> unit
    val exists : ('a -> bool) -> Set<'a> -> bool
    val forall : ('a -> bool) -> Set<'a> -> bool
    val minElement : Set<'a> -> 'a
    val maxElement : Set<'a> -> 'a
    val toList : Set<'a> -> 'a list
    val ofList : 'a list -> Set<'a>
    val toSeq : Set<'a> -> seq<'a>
    val ofSeq : seq<'a> -> Set<'a>
    val toArray : Set<'a> -> 'a array
    val ofArray : 'a array -> Set<'a>
