-- Random types from a fixed seed, with every pair of nine values of each (ADR 0280).
module Main where
import Data.Ord (Down(..))
nan :: Double
nan = 0/0
data W = W Double Int deriving (Eq)
instance Ord W where { W a b <= W c d = b < d || a <= c }
data T0 = C0x0 { f0x0x0 :: (Down Int) } deriving (Eq, Ord)
v0 :: [T0]
v0 = [(C0x0 (Down 1)), (C0x0 (Down 2)), (C0x0 (Down 1)), (C0x0 (Down 2)), (C0x0 (Down 2)), (C0x0 (Down 1)), (C0x0 (Down 2)), (C0x0 (Down 2)), (C0x0 (Down 1))]
data T1 = C1x0  deriving (Eq, Ord)
v1 :: [T1]
v1 = [C1x0, C1x0, C1x0, C1x0, C1x0, C1x0, C1x0, C1x0, C1x0]
data T2 = C2x0 ((Down Double), Int) (Down (Down Double)) (Down [T0]) | C2x1 ((Either T0 T1), Double) | C2x2 (Maybe [Double]) | C2x3 (Maybe (Maybe Int)) deriving (Eq, Ord)
v2 :: [T2]
v2 = [(C2x1 ((Left (C0x0 (Down 2))), 1)), (C2x2 (Just [1])), (C2x3 (Just (Just 2))), (C2x0 ((Down 2), 1) (Down (Down 2)) (Down [])), (C2x1 ((Right C1x0), 2)), (C2x2 Nothing), (C2x2 Nothing), (C2x3 Nothing), (C2x1 ((Left (C0x0 (Down 1))), 2))]
data T3 = C3x0 ((Maybe T1), Double) | C3x1  | C3x2  deriving (Eq, Ord)
v3 :: [T3]
v3 = [C3x1, C3x1, C3x1, C3x1, C3x1, (C3x0 ((Just C1x0), nan)), C3x2, C3x1, (C3x0 ((Just C1x0), 2))]
data T4 = C4x0 (Down (Maybe Double)) (Either (T0, T3) Double) ((Down W), W) | C4x1 [(Down W)] | C4x2 [Double] deriving (Eq, Ord)
v4 :: [T4]
v4 = [(C4x1 [(Down (W nan 1)),(Down (W nan 1))]), (C4x2 [1,1]), (C4x2 []), (C4x0 (Down Nothing) (Left ((C0x0 (Down 2)), (C3x0 (Nothing, nan)))) ((Down (W 1 1)), (W 1 2))), (C4x2 [2,nan]), (C4x1 [(Down (W 1 1)),(Down (W nan 1))]), (C4x1 [(Down (W nan 1)),(Down (W nan 2))]), (C4x0 (Down Nothing) (Left ((C0x0 (Down 1)), (C3x0 ((Just C1x0), 1)))) ((Down (W nan 1)), (W 1 2))), (C4x0 (Down (Just 1)) (Left ((C0x0 (Down 2)), (C3x0 ((Just C1x0), nan)))) ((Down (W nan 2)), (W 1 2)))]
data T5 = C5x0 ((Maybe Double), T4) (Either Double Double) | C5x1  | C5x2  | C5x3 (Either T1 W) (Down (Double, T3)) [(T1, Double)] deriving (Eq, Ord)
v5 :: [T5]
v5 = [C5x1, (C5x0 ((Just 2), (C4x0 (Down Nothing) (Right nan) ((Down (W nan 1)), (W nan 1)))) (Left 1)), (C5x0 (Nothing, (C4x2 [2,1])) (Left 2)), (C5x3 (Right (W 1 1)) (Down (2, C3x2)) []), (C5x0 ((Just 1), (C4x1 [])) (Right 2)), C5x1, (C5x0 ((Just 1), (C4x0 (Down (Just 1)) (Right 2) ((Down (W 1 2)), (W 1 1)))) (Left 2)), (C5x0 ((Just nan), (C4x2 [2])) (Left nan)), C5x2]
data T6 = C6x0 (Down T1) [T4] | C6x1 ((Either T5 T0), Double) (Either (Down W) Double) (T0, T1) | C6x2  | C6x3 [(Either T2 T2)] Int (Either [Int] T3) | C6x4 [(Either T0 W)] (Either (Maybe T5) Double) (Either T5 T4) deriving (Eq, Ord)
v6 :: [T6]
v6 = [C6x2, (C6x0 (Down C1x0) []), (C6x3 [(Right (C2x3 (Just (Just 1))))] 2 (Right (C3x0 ((Just C1x0), nan)))), C6x2, (C6x0 (Down C1x0) []), C6x2, (C6x4 [] (Left (Just C5x2)) (Right (C4x0 (Down Nothing) (Left ((C0x0 (Down 1)), C3x2)) ((Down (W 1 2)), (W nan 1))))), (C6x4 [(Left (C0x0 (Down 1))),(Right (W 1 2))] (Right 2) (Right (C4x2 [nan,2]))), C6x2]
data T7 = C7x0 [[T0]] | C7x1 (Either (Down Double) Int) | C7x2 (Down (Down Int)) | C7x3  deriving (Eq, Ord)
v7 :: [T7]
v7 = [C7x3, (C7x1 (Left (Down nan))), (C7x1 (Left (Down 1))), (C7x2 (Down (Down 1))), (C7x0 []), (C7x2 (Down (Down 1))), C7x3, (C7x1 (Left (Down 2))), (C7x1 (Right 2))]
data T8 = C8x0 !(Down (Down W)) !(Either (Maybe T3) T7) !(Either (Maybe T5) T0) deriving (Eq, Ord)
v8 :: [T8]
v8 = [(C8x0 (Down (Down (W nan 1))) (Right (C7x2 (Down (Down 1)))) (Left (Just C5x2))), (C8x0 (Down (Down (W 1 1))) (Left (Just C3x2)) (Left (Just C5x1))), (C8x0 (Down (Down (W 1 1))) (Right (C7x2 (Down (Down 1)))) (Right (C0x0 (Down 1)))), (C8x0 (Down (Down (W nan 1))) (Right (C7x2 (Down (Down 2)))) (Left Nothing)), (C8x0 (Down (Down (W nan 1))) (Left (Just (C3x0 ((Just C1x0), 1)))) (Right (C0x0 (Down 1)))), (C8x0 (Down (Down (W 1 2))) (Left (Just (C3x0 ((Just C1x0), 2)))) (Right (C0x0 (Down 1)))), (C8x0 (Down (Down (W nan 2))) (Left (Just C3x1)) (Right (C0x0 (Down 1)))), (C8x0 (Down (Down (W nan 1))) (Left (Just C3x1)) (Left Nothing)), (C8x0 (Down (Down (W 1 1))) (Right (C7x2 (Down (Down 1)))) (Left (Just C5x1)))]
data T9 = C9x0 (Maybe (Down T8)) deriving (Eq, Ord)
v9 :: [T9]
v9 = [(C9x0 Nothing), (C9x0 (Just (Down (C8x0 (Down (Down (W nan 1))) (Right C7x3) (Right (C0x0 (Down 1))))))), (C9x0 (Just (Down (C8x0 (Down (Down (W 1 2))) (Left (Just C3x1)) (Right (C0x0 (Down 2))))))), (C9x0 (Just (Down (C8x0 (Down (Down (W 1 1))) (Left (Just C3x2)) (Right (C0x0 (Down 2))))))), (C9x0 (Just (Down (C8x0 (Down (Down (W 1 1))) (Right (C7x1 (Right 1))) (Left (Just (C5x3 (Right (W 1 1)) (Down (2, C3x2)) [(C1x0, 2),(C1x0, 2)]))))))), (C9x0 (Just (Down (C8x0 (Down (Down (W 1 1))) (Left Nothing) (Right (C0x0 (Down 1))))))), (C9x0 (Just (Down (C8x0 (Down (Down (W nan 1))) (Left (Just C3x1)) (Left Nothing))))), (C9x0 (Just (Down (C8x0 (Down (Down (W nan 2))) (Right (C7x2 (Down (Down 2)))) (Left (Just (C5x3 (Right (W nan 2)) (Down (1, C3x1)) []))))))), (C9x0 Nothing)]
newtype T10 = C10x0 { f10x0x0 :: (Maybe (Down Double)) } deriving (Eq, Ord)
v10 :: [T10]
v10 = [(C10x0 Nothing), (C10x0 (Just (Down 1))), (C10x0 (Just (Down nan))), (C10x0 (Just (Down 2))), (C10x0 (Just (Down 2))), (C10x0 (Just (Down 1))), (C10x0 (Just (Down 1))), (C10x0 Nothing), (C10x0 (Just (Down 2)))]
data T11 = C11x0  | C11x1 (Maybe T0) (Down [T5]) (Down (Int, Int)) | C11x2 [T2] [Int] | C11x3 T10 deriving (Eq, Ord)
v11 :: [T11]
v11 = [(C11x3 (C10x0 Nothing)), C11x0, C11x0, C11x0, (C11x1 Nothing (Down [C5x1]) (Down (2, 1))), (C11x3 (C10x0 (Just (Down 1)))), (C11x3 (C10x0 (Just (Down 2)))), (C11x3 (C10x0 (Just (Down 2)))), C11x0]
data T12 = C12x0  deriving (Eq, Ord)
v12 :: [T12]
v12 = [C12x0, C12x0, C12x0, C12x0, C12x0, C12x0, C12x0, C12x0, C12x0]
data T13 = C13x0 { f13x0x0 :: [(Either T3 W)], f13x0x1 :: (Down [T8]), f13x0x2 :: (Down (Maybe W)) } | C13x1 { f13x1x0 :: (Either [T0] T9) } | C13x2  | C13x3 { f13x3x0 :: [Double], f13x3x1 :: (T12, Double) } deriving (Eq, Ord)
v13 :: [T13]
v13 = [(C13x0 [] (Down [(C8x0 (Down (Down (W 1 2))) (Left (Just C3x1)) (Right (C0x0 (Down 2)))),(C8x0 (Down (Down (W nan 2))) (Left (Just C3x1)) (Right (C0x0 (Down 1))))]) (Down Nothing)), C13x2, C13x2, C13x2, C13x2, (C13x1 (Right (C9x0 (Just (Down (C8x0 (Down (Down (W 1 2))) (Left Nothing) (Right (C0x0 (Down 1))))))))), (C13x1 (Left [(C0x0 (Down 2))])), C13x2, (C13x3 [2,1] (C12x0, 2))]
data T14 = C14x0  | C14x1 [T6] | C14x2 (Either Double T12) [(Either T11 T13)] | C14x3  deriving (Eq, Ord)
v14 :: [T14]
v14 = [(C14x1 [C6x2]), C14x0, C14x0, C14x0, (C14x1 []), C14x3, C14x0, (C14x1 [(C6x0 (Down C1x0) [(C4x1 [(Down (W 1 2)),(Down (W 1 2))]),(C4x0 (Down (Just 1)) (Left ((C0x0 (Down 2)), C3x2)) ((Down (W nan 1)), (W nan 2)))])]), C14x3]
newtype T15 = C15x0 (Either [T3] T1) deriving (Eq, Ord)
v15 :: [T15]
v15 = [(C15x0 (Right C1x0)), (C15x0 (Left [C3x1])), (C15x0 (Right C1x0)), (C15x0 (Right C1x0)), (C15x0 (Left [C3x2])), (C15x0 (Left [C3x1,(C3x0 ((Just C1x0), 1))])), (C15x0 (Left [(C3x0 (Nothing, nan))])), (C15x0 (Right C1x0)), (C15x0 (Left [C3x1]))]
data T16 = C16x0 (Maybe (Double, T12)) | C16x1 (Down [T6]) [(Either T10 W)] | C16x2 ((T9, T6), T8) | C16x3  deriving (Eq, Ord)
v16 :: [T16]
v16 = [(C16x2 (((C9x0 (Just (Down (C8x0 (Down (Down (W 1 1))) (Right C7x3) (Right (C0x0 (Down 1))))))), (C6x3 [(Right (C2x3 Nothing)),(Right (C2x3 Nothing))] 1 (Left []))), (C8x0 (Down (Down (W nan 1))) (Right (C7x2 (Down (Down 2)))) (Left Nothing)))), (C16x1 (Down [(C6x1 ((Right (C0x0 (Down 1))), 2) (Right nan) ((C0x0 (Down 2)), C1x0))]) [(Left (C10x0 Nothing)),(Left (C10x0 (Just (Down 2))))]), C16x3, (C16x0 Nothing), C16x3, C16x3, C16x3, (C16x2 (((C9x0 Nothing), (C6x0 (Down C1x0) [(C4x1 [(Down (W 1 2)),(Down (W nan 2))]),(C4x0 (Down (Just 1)) (Left ((C0x0 (Down 1)), (C3x0 (Nothing, 1)))) ((Down (W 1 2)), (W 1 2)))])), (C8x0 (Down (Down (W 1 1))) (Left (Just C3x1)) (Right (C0x0 (Down 1)))))), C16x3]
data T17 = C17x0  deriving (Eq, Ord)
v17 :: [T17]
v17 = [C17x0, C17x0, C17x0, C17x0, C17x0, C17x0, C17x0, C17x0, C17x0]
data T18 = C18x0  | C18x1 [(Maybe T12)] | C18x2 ((T17, T16), T7) (Down [W]) (Maybe (Down T5)) deriving (Eq, Ord)
v18 :: [T18]
v18 = [(C18x2 ((C17x0, C16x3), C7x3) (Down [(W nan 2),(W nan 2)]) Nothing), (C18x2 ((C17x0, (C16x2 (((C9x0 (Just (Down (C8x0 (Down (Down (W nan 2))) (Right (C7x2 (Down (Down 2)))) (Right (C0x0 (Down 2))))))), (C6x3 [(Left (C2x1 ((Right C1x0), nan))),(Left (C2x2 (Just [])))] 2 (Left []))), (C8x0 (Down (Down (W 1 1))) (Left (Just C3x2)) (Right (C0x0 (Down 2))))))), (C7x2 (Down (Down 2)))) (Down [(W 1 1)]) (Just (Down C5x1))), C18x0, C18x0, C18x0, C18x0, (C18x2 ((C17x0, (C16x2 (((C9x0 (Just (Down (C8x0 (Down (Down (W nan 1))) (Left (Just C3x1)) (Left (Just (C5x0 ((Just 1), (C4x2 [])) (Left 1)))))))), (C6x3 [] 2 (Right C3x1))), (C8x0 (Down (Down (W nan 1))) (Right (C7x1 (Right 1))) (Right (C0x0 (Down 2))))))), C7x3) (Down []) (Just (Down C5x1))), (C18x1 []), (C18x1 [Nothing,Nothing])]
data T19 = C19x0  | C19x1 (Maybe (Down T7)) (Either (Down T11) Double) (Either T12 T10) deriving (Eq, Ord)
v19 :: [T19]
v19 = [(C19x1 (Just (Down (C7x2 (Down (Down 2))))) (Right 2) (Right (C10x0 (Just (Down nan))))), C19x0, C19x0, (C19x1 (Just (Down (C7x0 [[(C0x0 (Down 1)),(C0x0 (Down 1))]]))) (Left (Down (C11x1 Nothing (Down [(C5x0 ((Just 1), (C4x2 [nan])) (Left 2))]) (Down (1, 2))))) (Right (C10x0 Nothing))), (C19x1 (Just (Down (C7x1 (Left (Down 1))))) (Right 1) (Right (C10x0 (Just (Down 2))))), C19x0, C19x0, C19x0, (C19x1 Nothing (Left (Down C11x0)) (Left C12x0))]
data T20 = C20x0  | C20x1 (Maybe [T5]) (Either T4 T14) | C20x2  | C20x3 ((W, T16), T6) (Either (Down T7) T9) [(Down T9)] | C20x4 (Either (Either T4 T5) T4) (Maybe (Down T8)) (Either T8 T1) deriving (Eq, Ord)
v20 :: [T20]
v20 = [(C20x4 (Right (C4x2 [])) Nothing (Left (C8x0 (Down (Down (W nan 2))) (Right (C7x0 [])) (Left (Just (C5x0 ((Just 1), (C4x2 [])) (Left nan))))))), C20x2, (C20x4 (Right (C4x2 [1,nan])) (Just (Down (C8x0 (Down (Down (W 1 2))) (Right C7x3) (Left (Just (C5x0 ((Just nan), (C4x2 [])) (Left 2))))))) (Left (C8x0 (Down (Down (W nan 2))) (Left (Just C3x1)) (Right (C0x0 (Down 1)))))), C20x0, C20x2, C20x0, (C20x3 (((W nan 2), (C16x1 (Down []) [(Right (W 1 1)),(Right (W nan 2))])), (C6x4 [] (Left (Just (C5x0 (Nothing, (C4x0 (Down (Just nan)) (Right 1) ((Down (W 1 1)), (W nan 2)))) (Right nan)))) (Right (C4x0 (Down (Just 2)) (Right nan) ((Down (W nan 1)), (W nan 1)))))) (Right (C9x0 (Just (Down (C8x0 (Down (Down (W nan 1))) (Left (Just C3x1)) (Left (Just (C5x3 (Left C1x0) (Down (1, (C3x0 ((Just C1x0), nan)))) [])))))))) [(Down (C9x0 (Just (Down (C8x0 (Down (Down (W 1 2))) (Right C7x3) (Right (C0x0 (Down 1)))))))),(Down (C9x0 Nothing))]), (C20x3 (((W 1 2), C16x3), (C6x3 [(Left (C2x1 ((Right C1x0), 1))),(Left (C2x0 ((Down nan), 1) (Down (Down 2)) (Down [])))] 2 (Right (C3x0 ((Just C1x0), nan))))) (Right (C9x0 (Just (Down (C8x0 (Down (Down (W 1 1))) (Right (C7x0 [])) (Right (C0x0 (Down 1)))))))) []), C20x0]
data T21 = C21x0 Int (Down T6) | C21x1 (Either T5 T7) (Maybe (Either T2 T15)) deriving (Eq, Ord)
v21 :: [T21]
v21 = [(C21x1 (Right (C7x2 (Down (Down 1)))) (Just (Right (C15x0 (Left [C3x2,C3x2]))))), (C21x1 (Right (C7x0 [[],[(C0x0 (Down 2))]])) (Just (Left (C2x3 (Just Nothing))))), (C21x0 2 (Down (C6x4 [(Right (W nan 1)),(Right (W nan 1))] (Left (Just (C5x0 ((Just 2), (C4x0 (Down (Just 2)) (Left ((C0x0 (Down 2)), C3x2)) ((Down (W nan 2)), (W 1 2)))) (Right nan)))) (Right (C4x0 (Down (Just nan)) (Right 1) ((Down (W 1 1)), (W 1 1))))))), (C21x0 1 (Down (C6x1 ((Right (C0x0 (Down 1))), 1) (Left (Down (W 1 1))) ((C0x0 (Down 1)), C1x0)))), (C21x0 2 (Down (C6x0 (Down C1x0) []))), (C21x1 (Left (C5x0 ((Just nan), (C4x1 [(Down (W nan 1))])) (Left nan))) Nothing), (C21x0 1 (Down (C6x3 [(Right (C2x0 ((Down nan), 2) (Down (Down 2)) (Down [(C0x0 (Down 1))]))),(Right (C2x1 ((Left (C0x0 (Down 2))), 2)))] 1 (Left [])))), (C21x1 (Left (C5x0 ((Just 1), (C4x1 [(Down (W 1 2)),(Down (W nan 2))])) (Left nan))) (Just (Right (C15x0 (Right C1x0))))), (C21x0 1 (Down (C6x1 ((Left (C5x0 (Nothing, (C4x0 (Down (Just nan)) (Left ((C0x0 (Down 2)), C3x2)) ((Down (W nan 1)), (W nan 2)))) (Right 1))), 2) (Left (Down (W 1 1))) ((C0x0 (Down 1)), C1x0))))]
data T22 = C22x0 (Either (T21, T4) T8) (Either T6 T21) | C22x1 [(Down T15)] (Maybe (T6, T7)) | C22x2 (Either T20 T12) (Maybe (Maybe W)) | C22x3  | C22x4  deriving (Eq, Ord)
v22 :: [T22]
v22 = [(C22x0 (Right (C8x0 (Down (Down (W nan 2))) (Left Nothing) (Left (Just (C5x3 (Right (W nan 1)) (Down (2, (C3x0 ((Just C1x0), 1)))) [(C1x0, 1),(C1x0, 2)]))))) (Right (C21x0 2 (Down C6x2)))), (C22x0 (Right (C8x0 (Down (Down (W nan 1))) (Left (Just C3x1)) (Right (C0x0 (Down 2))))) (Left (C6x3 [] 1 (Right C3x1)))), (C22x1 [(Down (C15x0 (Left [C3x1,C3x2]))),(Down (C15x0 (Left [])))] (Just ((C6x0 (Down C1x0) [(C4x1 [(Down (W nan 1))])]), (C7x2 (Down (Down 1)))))), C22x4, (C22x2 (Right C12x0) (Just (Just (W nan 2)))), (C22x2 (Left (C20x3 (((W nan 2), (C16x1 (Down [(C6x0 (Down C1x0) [(C4x0 (Down (Just 2)) (Right nan) ((Down (W nan 2)), (W nan 2))),(C4x2 [nan,1])])]) [])), (C6x3 [] 2 (Left []))) (Left (Down C7x3)) [(Down (C9x0 Nothing)),(Down (C9x0 Nothing))])) (Just (Just (W nan 1)))), C22x3, (C22x0 (Right (C8x0 (Down (Down (W 1 1))) (Right (C7x2 (Down (Down 2)))) (Left (Just (C5x3 (Right (W 1 1)) (Down (2, C3x2)) []))))) (Right (C21x0 2 (Down (C6x0 (Down C1x0) [(C4x0 (Down Nothing) (Right nan) ((Down (W nan 2)), (W 1 1)))]))))), (C22x0 (Left ((C21x1 (Right (C7x1 (Right 2))) (Just (Left (C2x1 ((Left (C0x0 (Down 1))), 2))))), (C4x0 (Down (Just 1)) (Left ((C0x0 (Down 2)), C3x2)) ((Down (W nan 2)), (W nan 2))))) (Left C6x2))]
data T23 = C23x0 { f23x0x0 :: T19 } | C23x1 { f23x1x0 :: (Down (Maybe T21)) } | C23x2  deriving (Eq, Ord)
v23 :: [T23]
v23 = [(C23x1 (Down (Just (C21x0 1 (Down C6x2))))), (C23x1 (Down (Just (C21x0 2 (Down (C6x1 ((Left (C5x0 ((Just 1), (C4x1 [(Down (W nan 2)),(Down (W 1 2))])) (Left nan))), 2) (Right 1) ((C0x0 (Down 2)), C1x0))))))), (C23x0 C19x0), C23x2, (C23x0 C19x0), C23x2, C23x2, (C23x1 (Down Nothing)), (C23x1 (Down (Just (C21x0 1 (Down C6x2)))))]
data T24 = C24x0 T22 [(Either T22 T13)] (Either (Maybe T10) T5) | C24x1 (Either (Either T12 T14) T2) [T14] ((Down T20), Double) | C24x2 (Either T1 T18) deriving (Eq, Ord)
v24 :: [T24]
v24 = [(C24x1 (Left (Right C14x3)) [] ((Down (C20x1 (Just [(C5x0 ((Just 2), (C4x2 [nan,1])) (Right 2))]) (Right (C14x1 [(C6x3 [] 2 (Right C3x1)),(C6x0 (Down C1x0) [(C4x2 [nan,1])])])))), 1)), (C24x0 (C22x1 [] (Just (C6x2, (C7x2 (Down (Down 2)))))) [(Right C13x2),(Left (C22x1 [(Down (C15x0 (Left [C3x1,C3x2])))] (Just ((C6x0 (Down C1x0) [(C4x1 [])]), (C7x1 (Right 1))))))] (Right C5x1)), (C24x1 (Left (Left C12x0)) [(C14x1 [(C6x0 (Down C1x0) [(C4x1 []),(C4x2 [nan])]),C6x2]),C14x3] ((Down (C20x3 (((W 1 1), (C16x2 (((C9x0 (Just (Down (C8x0 (Down (Down (W nan 2))) (Right (C7x2 (Down (Down 2)))) (Right (C0x0 (Down 1))))))), (C6x3 [(Right (C2x0 ((Down nan), 2) (Down (Down 1)) (Down [(C0x0 (Down 1)),(C0x0 (Down 2))])))] 1 (Left []))), (C8x0 (Down (Down (W 1 1))) (Left Nothing) (Right (C0x0 (Down 1))))))), (C6x3 [(Left (C2x1 ((Left (C0x0 (Down 1))), 2))),(Right (C2x3 Nothing))] 2 (Left [1]))) (Right (C9x0 (Just (Down (C8x0 (Down (Down (W 1 2))) (Right (C7x2 (Down (Down 2)))) (Right (C0x0 (Down 1)))))))) [])), nan)), (C24x0 (C22x0 (Left ((C21x0 2 (Down C6x2)), (C4x1 [(Down (W 1 2))]))) (Right (C21x1 (Right C7x3) Nothing))) [(Right (C13x1 (Left [])))] (Right C5x1)), (C24x1 (Left (Right (C14x1 [(C6x4 [(Right (W nan 1))] (Left (Just C5x1)) (Left C5x1)),C6x2]))) [(C14x2 (Right C12x0) [])] ((Down (C20x4 (Left (Left (C4x1 []))) (Just (Down (C8x0 (Down (Down (W 1 1))) (Right (C7x0 [[(C0x0 (Down 1)),(C0x0 (Down 2))]])) (Left Nothing)))) (Left (C8x0 (Down (Down (W 1 2))) (Left (Just C3x1)) (Left (Just (C5x3 (Left C1x0) (Down (1, C3x2)) [(C1x0, 1)]))))))), 2)), (C24x2 (Left C1x0)), (C24x1 (Left (Left C12x0)) [(C14x2 (Right C12x0) []),(C14x2 (Left 2) [])] ((Down (C20x4 (Right (C4x0 (Down (Just 2)) (Left ((C0x0 (Down 1)), (C3x0 (Nothing, 1)))) ((Down (W nan 1)), (W 1 2)))) Nothing (Left (C8x0 (Down (Down (W nan 2))) (Right C7x3) (Left Nothing))))), nan)), (C24x0 (C22x0 (Left ((C21x0 2 (Down C6x2)), (C4x0 (Down (Just 1)) (Right 2) ((Down (W nan 2)), (W nan 1))))) (Left (C6x3 [(Right (C2x0 ((Down nan), 1) (Down (Down 1)) (Down [(C0x0 (Down 1)),(C0x0 (Down 1))]))),(Right (C2x2 Nothing))] 1 (Left [])))) [(Right C13x2)] (Right (C5x3 (Left C1x0) (Down (2, C3x1)) [(C1x0, 2),(C1x0, nan)]))), (C24x2 (Right C18x0))]
data T25 = C25x0  | C25x1 (Down (T1, Double)) | C25x2 (Either (Down T16) T13) (Down (Maybe T6)) | C25x3 (Down (Either T1 Int)) deriving (Eq, Ord)
v25 :: [T25]
v25 = [(C25x3 (Down (Left C1x0))), (C25x2 (Left (Down (C16x1 (Down [(C6x4 [] (Left (Just (C5x3 (Left C1x0) (Down (nan, (C3x0 ((Just C1x0), nan)))) [(C1x0, 1)]))) (Left C5x1)),C6x2]) [(Left (C10x0 (Just (Down 2)))),(Left (C10x0 (Just (Down 2))))]))) (Down Nothing)), C25x0, C25x0, C25x0, (C25x2 (Right (C13x3 [] (C12x0, 2))) (Down (Just C6x2))), (C25x2 (Right (C13x1 (Left [(C0x0 (Down 2))]))) (Down Nothing)), (C25x1 (Down (C1x0, 1))), C25x0]
data T26 = C26x0 (Down T14) | C26x1 ((Either T3 T10), T15) (Maybe [T20]) [(T13, T0)] deriving (Eq, Ord)
v26 :: [T26]
v26 = [(C26x0 (Down (C14x2 (Left 1) [(Left (C11x3 (C10x0 (Just (Down nan))))),(Left (C11x2 [(C2x3 Nothing),(C2x2 (Just [2]))] [1,2]))]))), (C26x1 ((Right (C10x0 (Just (Down 1)))), (C15x0 (Left [C3x2,C3x1]))) Nothing [((C13x3 [nan,2] (C12x0, nan)), (C0x0 (Down 2)))]), (C26x1 ((Left C3x1), (C15x0 (Left [C3x2]))) (Just [C20x2]) [((C13x1 (Left [])), (C0x0 (Down 2))),((C13x3 [] (C12x0, nan)), (C0x0 (Down 1)))]), (C26x0 (Down C14x3)), (C26x0 (Down C14x0)), (C26x0 (Down (C14x2 (Right C12x0) [(Right (C13x3 [nan,1] (C12x0, nan)))]))), (C26x1 ((Right (C10x0 Nothing)), (C15x0 (Right C1x0))) (Just []) [((C13x3 [nan] (C12x0, nan)), (C0x0 (Down 2)))]), (C26x1 ((Left C3x1), (C15x0 (Left []))) (Just [(C20x3 (((W nan 2), (C16x2 (((C9x0 (Just (Down (C8x0 (Down (Down (W 1 2))) (Left (Just C3x2)) (Left (Just C5x2)))))), (C6x0 (Down C1x0) [])), (C8x0 (Down (Down (W 1 1))) (Right (C7x0 [[(C0x0 (Down 2)),(C0x0 (Down 2))],[(C0x0 (Down 2)),(C0x0 (Down 2))]])) (Left (Just C5x1)))))), C6x2) (Right (C9x0 (Just (Down (C8x0 (Down (Down (W 1 2))) (Right (C7x2 (Down (Down 2)))) (Left (Just C5x1))))))) [])]) [((C13x1 (Right (C9x0 (Just (Down (C8x0 (Down (Down (W nan 2))) (Left (Just (C3x0 ((Just C1x0), 1)))) (Right (C0x0 (Down 2))))))))), (C0x0 (Down 1))),((C13x3 [1,2] (C12x0, 2)), (C0x0 (Down 1)))]), (C26x0 (Down C14x3))]
data T27 = C27x0 (Maybe W) [(T21, T16)] (W, T15) | C27x1 (Maybe (Maybe T19)) deriving (Eq, Ord)
v27 :: [T27]
v27 = [(C27x1 (Just (Just C19x0))), (C27x0 (Just (W 1 2)) [((C21x0 1 (Down (C6x3 [(Right (C2x0 ((Down 1), 1) (Down (Down nan)) (Down []))),(Right (C2x2 (Just [])))] 2 (Left [])))), (C16x1 (Down []) [(Right (W nan 1))])),((C21x0 1 (Down (C6x0 (Down C1x0) [(C4x1 [])]))), (C16x0 (Just (nan, C12x0))))] ((W nan 1), (C15x0 (Right C1x0)))), (C27x0 Nothing [] ((W nan 1), (C15x0 (Right C1x0)))), (C27x1 (Just Nothing)), (C27x1 (Just (Just (C19x1 (Just (Down C7x3)) (Right 1) (Left C12x0))))), (C27x1 (Just (Just (C19x1 Nothing (Left (Down (C11x2 [(C2x2 (Just [1,2])),(C2x1 ((Right C1x0), 1))] [2,2]))) (Left C12x0))))), (C27x1 (Just (Just (C19x1 Nothing (Left (Down (C11x3 (C10x0 Nothing)))) (Right (C10x0 (Just (Down 1)))))))), (C27x0 (Just (W 1 2)) [((C21x0 1 (Down (C6x1 ((Right (C0x0 (Down 2))), nan) (Right nan) ((C0x0 (Down 2)), C1x0)))), C16x3),((C21x0 1 (Down (C6x0 (Down C1x0) []))), (C16x1 (Down [(C6x3 [(Right (C2x2 (Just [])))] 2 (Right C3x2)),(C6x4 [(Right (W nan 1))] (Left (Just (C5x3 (Right (W 1 2)) (Down (nan, C3x2)) []))) (Right (C4x1 [])))]) []))] ((W nan 1), (C15x0 (Right C1x0)))), (C27x0 Nothing [] ((W 1 1), (C15x0 (Left []))))]
data T28 = C28x0 T22 [[T24]] | C28x1 (Either (T25, T14) T10) (Either (Maybe T17) T16) [(Down T12)] | C28x2  | C28x3  deriving (Eq, Ord)
v28 :: [T28]
v28 = [(C28x0 (C22x1 [(Down (C15x0 (Left [(C3x0 ((Just C1x0), 1))])))] (Just ((C6x1 ((Left C5x2), nan) (Left (Down (W 1 2))) ((C0x0 (Down 1)), C1x0)), (C7x2 (Down (Down 1)))))) [[],[(C24x2 (Right (C18x2 ((C17x0, (C16x0 Nothing)), (C7x2 (Down (Down 2)))) (Down [(W nan 1)]) Nothing)))]]), (C28x1 (Right (C10x0 Nothing)) (Left Nothing) [(Down C12x0)]), (C28x1 (Right (C10x0 (Just (Down 2)))) (Left Nothing) [(Down C12x0),(Down C12x0)]), (C28x0 (C22x1 [] (Just (C6x2, (C7x2 (Down (Down 2)))))) []), C28x2, (C28x1 (Left ((C25x1 (Down (C1x0, nan))), C14x3)) (Right (C16x0 (Just (1, C12x0)))) [(Down C12x0)]), (C28x1 (Right (C10x0 Nothing)) (Left (Just C17x0)) [(Down C12x0)]), C28x2, (C28x0 C22x4 [])]
data T29 = C29x0 (Either (Down T6) T24) | C29x1 (Down (Down T2)) | C29x2 T1 | C29x3  deriving (Eq, Ord)
v29 :: [T29]
v29 = [(C29x1 (Down (Down (C2x0 ((Down 1), 1) (Down (Down nan)) (Down [(C0x0 (Down 2))]))))), (C29x1 (Down (Down (C2x1 ((Right C1x0), 2))))), (C29x1 (Down (Down (C2x0 ((Down 1), 2) (Down (Down 1)) (Down [(C0x0 (Down 1))]))))), (C29x0 (Left (Down C6x2))), (C29x2 C1x0), (C29x1 (Down (Down (C2x3 Nothing)))), (C29x2 C1x0), (C29x1 (Down (Down (C2x1 ((Right C1x0), nan))))), (C29x1 (Down (Down (C2x1 ((Right C1x0), nan)))))]
t :: Ord a => Int -> [a] -> IO ()
t n vs = putStrLn (show n ++ " " ++ concat [ concatMap b [x < y, x <= y, x > y, x >= y] ++ show (fromEnum (compare x y)) ++ i (max x y) y ++ i (min x y) y | x <- vs, y <- vs])
b :: Bool -> String
b True = "T"
b False = "F"
i :: Ord a => a -> a -> String
i x y = show (fromEnum (compare x y))
main :: IO ()
main = do
  t 0 v0
  t 1 v1
  t 2 v2
  t 3 v3
  t 4 v4
  t 5 v5
  t 6 v6
  t 7 v7
  t 8 v8
  t 9 v9
  t 10 v10
  t 11 v11
  t 12 v12
  t 13 v13
  t 14 v14
  t 15 v15
  t 16 v16
  t 17 v17
  t 18 v18
  t 19 v19
  t 20 v20
  t 21 v21
  t 22 v22
  t 23 v23
  t 24 v24
  t 25 v25
  t 26 v26
  t 27 v27
  t 28 v28
  t 29 v29
