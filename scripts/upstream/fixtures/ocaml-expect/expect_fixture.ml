let%expect_test "repeated name" =
  [%expect {| |}];
  print_endline "first";
  [%expect {| first |}]
;;

let%expect_test "repeated name" =
  prerr_endline "second";
  [%expect {| second |}]
;;

let%expect_test _ =
  print_endline "actual";
  [%expect {| expected |}]
;;
