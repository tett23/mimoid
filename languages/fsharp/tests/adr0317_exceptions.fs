module Main
exception E1 of int
exception E2 of string * int
exception E0
exception E3 of name: string * values: int list
exception E4 of float * char * bool * string option
let kind (e: exn) =
  match e with
  | :? System.ArgumentNullException -> "ArgumentNull"
  | :? System.ArgumentOutOfRangeException -> "ArgumentOutOfRange"
  | :? System.ArgumentException -> "Argument"
  | :? System.DivideByZeroException -> "DivideByZero"
  | :? System.OverflowException -> "Overflow"
  | :? System.ArithmeticException -> "Arithmetic"
  | :? System.FormatException -> "Format"
  | :? System.IndexOutOfRangeException -> "IndexOutOfRange"
  | :? System.InvalidCastException -> "InvalidCast"
  | :? System.InvalidOperationException -> "InvalidOperation"
  | :? System.NullReferenceException -> "NullReference"
  | :? System.Collections.Generic.KeyNotFoundException -> "KeyNotFound"
  | :? System.SystemException -> "System"
  | :? MatchFailureException -> "MatchFailure"
  | E0 -> "E0"
  | E1 n -> sprintf "E1 %d" n
  | E2 (a, b) -> sprintf "E2 %s %d" a b
  | E3 (_, v) -> sprintf "E3 %d" v.Length
  | E4 (_, c, _, _) -> sprintf "E4 %c" c
  | Failure m -> "Failure " + m
  | _ -> "other"
let show name f = printfn "%s: %s" name (try f () |> ignore; "no" with e -> kind e + "|" + e.Message)
let e0 : int list = []
let a0 : int array = [||]
let l2 = [1; 2]
[<EntryPoint>]
let main _ =
  show "string->int" (fun () -> int "x")
  show "int ovf" (fun () -> int "99999999999")
  show "float" (fun () -> float "x")
  show "char" (fun () -> char "ab")
  show "div0" (fun () -> 1 / List.length e0)
  show "minovf" (fun () -> (-2147483647 - 1) / (List.length e0 - 1))
  show "idx" (fun () -> [|1|].[List.length l2])
  show "Option.get" (fun () -> Option.get (None: int option))
  show "ValueOption.get" (fun () -> ValueOption.get (ValueNone: int voption))
  show "List.head" (fun () -> List.head e0)
  show "List.tail" (fun () -> List.tail e0)
  show "List.last" (fun () -> List.last e0)
  show "List.map2 a" (fun () -> List.map2 (+) [1] [1; 2; 3])
  show "List.map2 b" (fun () -> List.map2 (+) [1; 2; 3] [1])
  show "List.reduce" (fun () -> List.reduce (+) e0)
  show "List.find" (fun () -> List.find (fun x -> x > 5) l2)
  show "List.pick" (fun () -> List.pick (fun _ -> (None: int option)) l2)
  show "List.take" (fun () -> List.take 5 l2)
  show "List.skip" (fun () -> List.skip 5 l2)
  show "List.zip" (fun () -> List.zip [1] [1; 2])
  show "List.zip b" (fun () -> List.zip [1; 2; 3] [1])
  show "List.min" (fun () -> List.min e0)
  show "List.max" (fun () -> List.max e0)
  show "List.minBy" (fun () -> List.minBy id e0)
  show "List.maxBy" (fun () -> List.maxBy id e0)
  show "List.item 5" (fun () -> List.item 5 l2)
  show "List.nth" (fun () -> l2.[5])
  show "List.item -1" (fun () -> List.item -1 l2)
  show "l.[-1]" (fun () -> l2.[-1])
  show "Array.create" (fun () -> Array.create -1 0)
  show "Array.zeroCreate" (fun () -> (Array.zeroCreate -1: int array))
  show "Array.init" (fun () -> Array.init -1 id)
  show "Array.reduce" (fun () -> Array.reduce (+) a0)
  show "Array.find" (fun () -> Array.find (fun x -> x > 5) a0)
  show "Array.head" (fun () -> Array.head a0)
  show "Array.last" (fun () -> Array.last a0)
  show "Array.min" (fun () -> Array.min a0)
  show "Array.max" (fun () -> Array.max a0)
  show "Seq.head" (fun () -> Seq.head (Seq.ofList e0))
  show "Seq.last" (fun () -> Seq.last (Seq.ofList e0))
  show "Seq.reduce" (fun () -> Seq.reduce (+) (Seq.ofList e0))
  show "Seq.find" (fun () -> Seq.find (fun x -> x > 5) (Seq.ofList e0))
  show "Seq.pick" (fun () -> Seq.pick (fun _ -> (None: int option)) (Seq.ofList e0))
  show "Seq.min" (fun () -> Seq.min (Seq.ofList e0))
  show "Seq.max" (fun () -> Seq.max (Seq.ofList e0))
  show "Seq.item" (fun () -> Seq.item 5 (Seq.ofList l2))
  show "Seq.item -1" (fun () -> Seq.item -1 (Seq.ofList l2))
  show "Seq.take" (fun () -> Seq.toList (Seq.take 5 (Seq.ofList l2)))
  show "Seq.skip" (fun () -> Seq.toList (Seq.skip 5 (Seq.ofList l2)))
  show "Map.find" (fun () -> Map.find 1 (Map.ofList [2, 3]))
  show "Set.min" (fun () -> Set.minElement (Set.ofList e0))
  show "Set.max" (fun () -> Set.maxElement (Set.ofList e0))
  show "failwith" (fun () -> failwith "a")
  show "invalidArg" (fun () -> invalidArg "x" "m")
  show "invalidOp" (fun () -> invalidOp "m")
  show "match" (fun () -> match List.length e0 with 1 -> 2)
  show "E0" (fun () -> raise E0)
  show "E1" (fun () -> raise (E1 4))
  show "E1-" (fun () -> raise (E1 -4))
  show "E2" (fun () -> raise (E2 ("a", 3)))
  show "E3" (fun () -> raise (E3 ("a\"b", [1; 2])))
  show "E4" (fun () -> raise (E4 (1.0, 'c', true, Some "x")))
  show "Failure" (fun () -> raise (Failure "f"))
  show "Exception()" (fun () -> raise (System.Exception ()))
  show "Exception" (fun () -> raise (System.Exception "x"))
  show "Argument()" (fun () -> raise (System.ArgumentException ()))
  show "Argument" (fun () -> raise (System.ArgumentException "x"))
  show "Argument2" (fun () -> raise (System.ArgumentException ("x", "p")))
  show "ArgumentNull()" (fun () -> raise (System.ArgumentNullException ()))
  show "ArgumentNull" (fun () -> raise (System.ArgumentNullException "p"))
  show "ArgumentNull2" (fun () -> raise (System.ArgumentNullException ("p", "m")))
  show "ArgumentOut()" (fun () -> raise (System.ArgumentOutOfRangeException ()))
  show "ArgumentOut" (fun () -> raise (System.ArgumentOutOfRangeException "p"))
  show "ArgumentOut2" (fun () -> raise (System.ArgumentOutOfRangeException ("p", "m")))
  show "InvalidOp()" (fun () -> raise (System.InvalidOperationException ()))
  show "InvalidCast()" (fun () -> raise (System.InvalidCastException ()))
  show "KeyNotFound()" (fun () -> raise (System.Collections.Generic.KeyNotFoundException ()))
  show "Format()" (fun () -> raise (System.FormatException ()))
  show "Overflow()" (fun () -> raise (System.OverflowException ()))
  show "DivideByZero()" (fun () -> raise (System.DivideByZeroException ()))
  show "Arithmetic()" (fun () -> raise (System.ArithmeticException ()))
  show "IndexOutOfRange()" (fun () -> raise (System.IndexOutOfRangeException ()))
  show "NullReference()" (fun () -> raise (System.NullReferenceException ()))
  show "System()" (fun () -> raise (System.SystemException ()))
  show "empty" (fun () -> failwith "")
  0
