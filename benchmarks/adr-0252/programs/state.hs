newtype St s a = St { runSt :: s -> (a, s) }
instance Functor (St s) where fmap f (St g) = St (\s -> let (a, t) = g s in (f a, t))
instance Applicative (St s) where { pure a = St (\s -> (a, s)); St f <*> St g = St (\s -> let { (h, t) = f s; (a, u) = g t } in (h a, u)) }
instance Monad (St s) where St g >>= k = St (\s -> let (a, t) = g s in runSt (k a) t)
tick :: Int -> St Int Int
tick k = St (\s -> let t = s * 3 + k in t `seq` (s, t `mod` 10007))
loop :: Int -> Int -> St Int Int
loop 0 acc = pure acc
loop n acc = do { a <- tick n; b <- tick a; let { c = (acc + a + b) `mod` 1000003 }; c `seq` loop (n - 1) c }
main :: IO ()
main = print (sum [fst (runSt (loop 200 0) i) | i <- [1 .. 400]])
