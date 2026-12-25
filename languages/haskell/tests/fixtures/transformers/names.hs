module Main where
import Control.Monad.Trans.Cont (ContT)
import Control.Monad.Trans.Except (ExceptT)
import Control.Monad.Trans.Reader (ReaderT)
import Control.Monad.Trans.State (StateT)
import Control.Monad.Trans.Writer (WriterT)
import Data.Functor.Identity (Identity)
import qualified Control.Applicative.Backwards as M0
import qualified Control.Applicative.Lift as M1
import qualified Control.Monad.Signatures as M2
import qualified Control.Monad.Trans.Accum as M3
import qualified Control.Monad.Trans.Class as M4
import qualified Control.Monad.Trans.Cont as M5
import qualified Control.Monad.Trans.Except as M6
import qualified Control.Monad.Trans.Identity as M7
import qualified Control.Monad.Trans.Maybe as M8
import qualified Control.Monad.Trans.RWS as M9
import qualified Control.Monad.Trans.RWS.CPS as M10
import qualified Control.Monad.Trans.RWS.Lazy as M11
import qualified Control.Monad.Trans.RWS.Strict as M12
import qualified Control.Monad.Trans.Reader as M13
import qualified Control.Monad.Trans.Select as M14
import qualified Control.Monad.Trans.State as M15
import qualified Control.Monad.Trans.State.Lazy as M16
import qualified Control.Monad.Trans.State.Strict as M17
import qualified Control.Monad.Trans.Writer as M18
import qualified Control.Monad.Trans.Writer.CPS as M19
import qualified Control.Monad.Trans.Writer.Lazy as M20
import qualified Control.Monad.Trans.Writer.Strict as M21
import qualified Data.Functor.Constant as M22
import qualified Data.Functor.Reverse as M23
import qualified Data.Functor.Contravariant as M24

-- Every name that the modules export in GHC 9.10.3, at the type that its source declares
-- (ADR 0201).

x1 :: f a -> M0.Backwards f a
x1 = M0.Backwards

x2 :: M0.Backwards f a -> f a
x2 = M0.forwards

x3 :: a -> M1.Lift f a
x3 = M1.Pure

x4 :: f a -> M1.Lift f a
x4 = M1.Other

x5 :: (Applicative f) => M1.Lift f a -> f a
x5 = M1.unLift

x6 :: (f a -> g a) -> M1.Lift f a -> M1.Lift g a
x6 = M1.mapLift

x7 :: (a -> r) -> (f a -> r) -> M1.Lift f a -> r
x7 = M1.elimLift

x8 :: M1.Errors e a -> Either e a
x8 = M1.runErrors

x9 :: e -> M1.Errors e a
x9 = M1.failure

x10 :: Either e a -> M1.Errors e a
x10 = M1.eitherToErrors

x11 :: (Monad m) => (w -> (a, w)) -> M3.AccumT w m a
x11 = M3.accum

x12 :: M3.Accum w a -> w -> (a, w)
x12 = M3.runAccum

x13 :: M3.Accum w a -> w -> w
x13 = M3.execAccum

x14 :: (Monoid w) => M3.Accum w a -> w -> a
x14 = M3.evalAccum

x15 :: ((a, w) -> (b, w)) -> M3.Accum w a -> M3.Accum w b
x15 = M3.mapAccum

x16 :: (w -> m (a, w)) -> M3.AccumT w m a
x16 = M3.AccumT

x17 :: M3.AccumT w m a -> w -> m (a, w)
x17 = M3.runAccumT

x18 :: (Monad m) => M3.AccumT w m a -> w -> m w
x18 = M3.execAccumT

x19 :: (Monad m, Monoid w) => M3.AccumT w m a -> w -> m a
x19 = M3.evalAccumT

x20 :: (m (a, w) -> n (b, w)) -> M3.AccumT w m a -> M3.AccumT w n b
x20 = M3.mapAccumT

x21 :: (Monoid w, Monad m) => M3.AccumT w m w
x21 = M3.look

x22 :: (Monoid w, Monad m) => (w -> a) -> M3.AccumT w m a
x22 = M3.looks

x23 :: (Monad m) => w -> M3.AccumT w m ()
x23 = M3.add

x24 :: M2.CallCC m (a, w) (b, w) -> M2.CallCC (M3.AccumT w m) a b
x24 = M3.liftCallCC

x25 :: M2.CallCC m (a, w) (b, w) -> M2.CallCC (M3.AccumT w m) a b
x25 = M3.liftCallCC'

x26 :: M2.Catch e m (a, w) -> M2.Catch e (M3.AccumT w m) a
x26 = M3.liftCatch

x27 :: (Monad m) => M2.Listen w m (a, s) -> M2.Listen w (M3.AccumT s m) a
x27 = M3.liftListen

x28 :: (Monad m) => M2.Pass w m (a, s) -> M2.Pass w (M3.AccumT s m) a
x28 = M3.liftPass

x29 :: (Functor m, Monoid w) => ReaderT w m a -> M3.AccumT w m a
x29 = M3.readerToAccumT

x30 :: WriterT w m a -> M3.AccumT w m a
x30 = M3.writerToAccumT

x31 :: (Functor m, Monoid s) => M3.AccumT s m a -> StateT s m a
x31 = M3.accumToStateT

x32 :: (M4.MonadTrans t, Monad m) => m a -> t m a
x32 = M4.lift

x33 :: ((a -> r) -> r) -> M5.Cont r a
x33 = M5.cont

x34 :: M5.Cont r a -> (a -> r) -> r
x34 = M5.runCont

x35 :: M5.Cont r r -> r
x35 = M5.evalCont

x36 :: (r -> r) -> M5.Cont r a -> M5.Cont r a
x36 = M5.mapCont

x37 :: ((b -> r) -> (a -> r)) -> M5.Cont r a -> M5.Cont r b
x37 = M5.withCont

x38 :: M5.Cont r r -> M5.Cont r' r
x38 = M5.reset

x39 :: ((a -> r) -> M5.Cont r r) -> M5.Cont r a
x39 = M5.shift

x40 :: ((a -> m r) -> m r) -> M5.ContT r m a
x40 = M5.ContT

x41 :: M5.ContT r m a -> (a -> m r) -> m r
x41 = M5.runContT

x42 :: (Monad m) => M5.ContT r m r -> m r
x42 = M5.evalContT

x43 :: (m r -> m r) -> M5.ContT r m a -> M5.ContT r m a
x43 = M5.mapContT

x44 :: ((b -> m r) -> (a -> m r)) -> M5.ContT r m a -> M5.ContT r m b
x44 = M5.withContT

x45 :: ((a -> M5.ContT r m b) -> M5.ContT r m a) -> M5.ContT r m a
x45 = M5.callCC

x46 :: (Monad m) => M5.ContT r m r -> M5.ContT r' m r
x46 = M5.resetT

x47 :: (Monad m) => ((a -> m r) -> M5.ContT r m r) -> M5.ContT r m a
x47 = M5.shiftT

x48 :: (Monad m) => m r' -> ((r' -> r') -> m r -> m r) -> (r' -> r') -> M5.ContT r m a -> M5.ContT r m a
x48 = M5.liftLocal

x49 :: (Monad m) => Either e a -> M6.ExceptT e m a
x49 = M6.except

x50 :: M6.Except e a -> Either e a
x50 = M6.runExcept

x51 :: (Either e a -> Either e' b) -> M6.Except e a -> M6.Except e' b
x51 = M6.mapExcept

x52 :: (e -> e') -> M6.Except e a -> M6.Except e' a
x52 = M6.withExcept

x53 :: m (Either e a) -> M6.ExceptT e m a
x53 = M6.ExceptT

x54 :: M6.ExceptT e m a -> m (Either e a)
x54 = M6.runExceptT

x55 :: (m (Either e a) -> n (Either e' b)) -> M6.ExceptT e m a -> M6.ExceptT e' n b
x55 = M6.mapExceptT

x56 :: (Functor m) => (e -> e') -> M6.ExceptT e m a -> M6.ExceptT e' m a
x56 = M6.withExceptT

x57 :: (Monad m) => e -> M6.ExceptT e m a
x57 = M6.throwE

x58 :: (Monad m) => M6.ExceptT e m a -> (e -> M6.ExceptT e' m a) -> M6.ExceptT e' m a
x58 = M6.catchE

x59 :: Monad m => (e -> M6.ExceptT e' m a) -> M6.ExceptT e m a -> M6.ExceptT e' m a
x59 = M6.handleE

x60 :: Monad m => M6.ExceptT e m a -> M6.ExceptT e m (Either e a)
x60 = M6.tryE

x61 :: Monad m => M6.ExceptT e m a -> M6.ExceptT e m () -> M6.ExceptT e m a
x61 = M6.finallyE

x62 :: M2.CallCC m (Either e a) (Either e b) -> M2.CallCC (M6.ExceptT e m) a b
x62 = M6.liftCallCC

x63 :: (Monad m) => M2.Listen w m (Either e a) -> M2.Listen w (M6.ExceptT e m) a
x63 = M6.liftListen

x64 :: (Monad m) => M2.Pass w m (Either e a) -> M2.Pass w (M6.ExceptT e m) a
x64 = M6.liftPass

x65 :: f a -> M7.IdentityT f a
x65 = M7.IdentityT

x66 :: M7.IdentityT f a -> f a
x66 = M7.runIdentityT

x67 :: (m a -> n b) -> M7.IdentityT m a -> M7.IdentityT n b
x67 = M7.mapIdentityT

x68 :: M2.Catch e m a -> M2.Catch e (M7.IdentityT m) a
x68 = M7.liftCatch

x69 :: M2.CallCC m a b -> M2.CallCC (M7.IdentityT m) a b
x69 = M7.liftCallCC

x70 :: m (Maybe a) -> M8.MaybeT m a
x70 = M8.MaybeT

x71 :: M8.MaybeT m a -> m (Maybe a)
x71 = M8.runMaybeT

x72 :: (m (Maybe a) -> n (Maybe b)) -> M8.MaybeT m a -> M8.MaybeT n b
x72 = M8.mapMaybeT

x73 :: (Applicative m) => Maybe b -> M8.MaybeT m b
x73 = M8.hoistMaybe

x74 :: (Functor m) => e -> M8.MaybeT m a -> ExceptT e m a
x74 = M8.maybeToExceptT

x75 :: (Functor m) => ExceptT e m a -> M8.MaybeT m a
x75 = M8.exceptToMaybeT

x76 :: M2.CallCC m (Maybe a) (Maybe b) -> M2.CallCC (M8.MaybeT m) a b
x76 = M8.liftCallCC

x77 :: M2.Catch e m (Maybe a) -> M2.Catch e (M8.MaybeT m) a
x77 = M8.liftCatch

x78 :: (Monad m) => M2.Listen w m (Maybe a) -> M2.Listen w (M8.MaybeT m) a
x78 = M8.liftListen

x79 :: (Monad m) => M2.Pass w m (Maybe a) -> M2.Pass w (M8.MaybeT m) a
x79 = M8.liftPass

x80 :: (Monoid w) => (r -> s -> (a, s, w)) -> M10.RWS r w s a
x80 = M10.rws

x81 :: (Monoid w) => M10.RWS r w s a -> r -> s -> (a, s, w)
x81 = M10.runRWS

x82 :: (Monoid w) => M10.RWS r w s a -> r -> s -> (a, w)
x82 = M10.evalRWS

x83 :: (Monoid w) => M10.RWS r w s a -> r -> s -> (s, w)
x83 = M10.execRWS

x84 :: (Monoid w, Monoid w') => ((a, s, w) -> (b, s, w')) -> M10.RWS r w s a -> M10.RWS r w' s b
x84 = M10.mapRWS

x85 :: (r' -> s -> (r, s)) -> M10.RWS r w s a -> M10.RWS r' w s a
x85 = M10.withRWS

x86 :: (Functor m, Monoid w) => (r -> s -> m (a, s, w)) -> M10.RWST r w s m a
x86 = M10.rwsT

x87 :: (Monoid w) => M10.RWST r w s m a -> r -> s -> m (a, s, w)
x87 = M10.runRWST

x88 :: (Monad m, Monoid w) => M10.RWST r w s m a -> r -> s -> m (a, w)
x88 = M10.evalRWST

x89 :: (Monad m, Monoid w) => M10.RWST r w s m a -> r -> s -> m (s, w)
x89 = M10.execRWST

x90 :: (Monad n, Monoid w, Monoid w') => (m (a, s, w) -> n (b, s, w')) -> M10.RWST r w s m a -> M10.RWST r w' s n b
x90 = M10.mapRWST

x91 :: (r' -> s -> (r, s)) -> M10.RWST r w s m a -> M10.RWST r' w s m a
x91 = M10.withRWST

x92 :: (Monad m) => (r -> a) -> M10.RWST r w s m a
x92 = M10.reader

x93 :: (Monad m) => M10.RWST r w s m r
x93 = M10.ask

x94 :: (r -> r) -> M10.RWST r w s m a -> M10.RWST r w s m a
x94 = M10.local

x95 :: (Monad m) => (r -> a) -> M10.RWST r w s m a
x95 = M10.asks

x96 :: (Monoid w, Monad m) => (a, w) -> M10.RWST r w s m a
x96 = M10.writer

x97 :: (Monoid w, Monad m) => w -> M10.RWST r w s m ()
x97 = M10.tell

x98 :: (Monoid w, Monad m) => M10.RWST r w s m a -> M10.RWST r w s m (a, w)
x98 = M10.listen

x99 :: (Monoid w, Monad m) => (w -> b) -> M10.RWST r w s m a -> M10.RWST r w s m (a, b)
x99 = M10.listens

x100 :: (Monoid w, Monoid w', Monad m) => M10.RWST r w s m (a, w -> w') -> M10.RWST r w' s m a
x100 = M10.pass

x101 :: (Monoid w, Monad m) => (w -> w) -> M10.RWST r w s m a -> M10.RWST r w s m a
x101 = M10.censor

x102 :: (Monad m) => (s -> (a, s)) -> M10.RWST r w s m a
x102 = M10.state

x103 :: (Monad m) =>M10.RWST r w s m s
x103 = M10.get

x104 :: (Monad m) =>s -> M10.RWST r w s m ()
x104 = M10.put

x105 :: (Monad m) =>(s -> s) -> M10.RWST r w s m ()
x105 = M10.modify

x106 :: (Monad m) =>(s -> a) -> M10.RWST r w s m a
x106 = M10.gets

x107 :: M2.CallCC m (a,s,w) (b,s,w) -> M2.CallCC (M10.RWST r w s m) a b
x107 = M10.liftCallCC

x108 :: M2.CallCC m (a,s,w) (b,s,w) -> M2.CallCC (M10.RWST r w s m) a b
x108 = M10.liftCallCC'

x109 :: M2.Catch e m (a,s,w) -> M2.Catch e (M10.RWST r w s m) a
x109 = M10.liftCatch

x110 :: (r -> s -> (a, s, w)) -> M11.RWS r w s a
x110 = M11.rws

x111 :: M11.RWS r w s a -> r -> s -> (a, s, w)
x111 = M11.runRWS

x112 :: M11.RWS r w s a -> r -> s -> (a, w)
x112 = M11.evalRWS

x113 :: M11.RWS r w s a -> r -> s -> (s, w)
x113 = M11.execRWS

x114 :: ((a, s, w) -> (b, s, w')) -> M11.RWS r w s a -> M11.RWS r w' s b
x114 = M11.mapRWS

x115 :: (r' -> s -> (r, s)) -> M11.RWS r w s a -> M11.RWS r' w s a
x115 = M11.withRWS

x116 :: (r -> s -> m (a, s, w)) -> M11.RWST r w s m a
x116 = M11.RWST

x117 :: M11.RWST r w s m a -> r -> s -> m (a, s, w)
x117 = M11.runRWST

x118 :: (Monad m) => M11.RWST r w s m a -> r -> s -> m (a, w)
x118 = M11.evalRWST

x119 :: (Monad m) => M11.RWST r w s m a -> r -> s -> m (s, w)
x119 = M11.execRWST

x120 :: (m (a, s, w) -> n (b, s, w')) -> M11.RWST r w s m a -> M11.RWST r w' s n b
x120 = M11.mapRWST

x121 :: (r' -> s -> (r, s)) -> M11.RWST r w s m a -> M11.RWST r' w s m a
x121 = M11.withRWST

x122 :: (Monoid w, Monad m) => (r -> a) -> M11.RWST r w s m a
x122 = M11.reader

x123 :: (Monoid w, Monad m) => M11.RWST r w s m r
x123 = M11.ask

x124 :: (r -> r) -> M11.RWST r w s m a -> M11.RWST r w s m a
x124 = M11.local

x125 :: (Monoid w, Monad m) => (r -> a) -> M11.RWST r w s m a
x125 = M11.asks

x126 :: (Monad m) => (a, w) -> M11.RWST r w s m a
x126 = M11.writer

x127 :: (Monad m) => w -> M11.RWST r w s m ()
x127 = M11.tell

x128 :: (Monad m) => M11.RWST r w s m a -> M11.RWST r w s m (a, w)
x128 = M11.listen

x129 :: (Monad m) => (w -> b) -> M11.RWST r w s m a -> M11.RWST r w s m (a, b)
x129 = M11.listens

x130 :: (Monad m) => M11.RWST r w s m (a, w -> w) -> M11.RWST r w s m a
x130 = M11.pass

x131 :: (Monad m) => (w -> w) -> M11.RWST r w s m a -> M11.RWST r w s m a
x131 = M11.censor

x132 :: (Monoid w, Monad m) => (s -> (a,s)) -> M11.RWST r w s m a
x132 = M11.state

x133 :: (Monoid w, Monad m) => M11.RWST r w s m s
x133 = M11.get

x134 :: (Monoid w, Monad m) => s -> M11.RWST r w s m ()
x134 = M11.put

x135 :: (Monoid w, Monad m) => (s -> s) -> M11.RWST r w s m ()
x135 = M11.modify

x136 :: (Monoid w, Monad m) => (s -> a) -> M11.RWST r w s m a
x136 = M11.gets

x137 :: (Monoid w) => M2.CallCC m (a,s,w) (b,s,w) -> M2.CallCC (M11.RWST r w s m) a b
x137 = M11.liftCallCC

x138 :: (Monoid w) => M2.CallCC m (a,s,w) (b,s,w) -> M2.CallCC (M11.RWST r w s m) a b
x138 = M11.liftCallCC'

x139 :: M2.Catch e m (a,s,w) -> M2.Catch e (M11.RWST r w s m) a
x139 = M11.liftCatch

x140 :: (r -> s -> (a, s, w)) -> M12.RWS r w s a
x140 = M12.rws

x141 :: M12.RWS r w s a -> r -> s -> (a, s, w)
x141 = M12.runRWS

x142 :: M12.RWS r w s a -> r -> s -> (a, w)
x142 = M12.evalRWS

x143 :: M12.RWS r w s a -> r -> s -> (s, w)
x143 = M12.execRWS

x144 :: ((a, s, w) -> (b, s, w')) -> M12.RWS r w s a -> M12.RWS r w' s b
x144 = M12.mapRWS

x145 :: (r' -> s -> (r, s)) -> M12.RWS r w s a -> M12.RWS r' w s a
x145 = M12.withRWS

x146 :: (r -> s -> m (a, s, w)) -> M12.RWST r w s m a
x146 = M12.RWST

x147 :: M12.RWST r w s m a -> r -> s -> m (a, s, w)
x147 = M12.runRWST

x148 :: (Monad m) => M12.RWST r w s m a -> r -> s -> m (a, w)
x148 = M12.evalRWST

x149 :: (Monad m) => M12.RWST r w s m a -> r -> s -> m (s, w)
x149 = M12.execRWST

x150 :: (m (a, s, w) -> n (b, s, w')) -> M12.RWST r w s m a -> M12.RWST r w' s n b
x150 = M12.mapRWST

x151 :: (r' -> s -> (r, s)) -> M12.RWST r w s m a -> M12.RWST r' w s m a
x151 = M12.withRWST

x152 :: (Monoid w, Monad m) => (r -> a) -> M12.RWST r w s m a
x152 = M12.reader

x153 :: (Monoid w, Monad m) => M12.RWST r w s m r
x153 = M12.ask

x154 :: (r -> r) -> M12.RWST r w s m a -> M12.RWST r w s m a
x154 = M12.local

x155 :: (Monoid w, Monad m) => (r -> a) -> M12.RWST r w s m a
x155 = M12.asks

x156 :: (Monad m) => (a, w) -> M12.RWST r w s m a
x156 = M12.writer

x157 :: (Monad m) => w -> M12.RWST r w s m ()
x157 = M12.tell

x158 :: (Monad m) => M12.RWST r w s m a -> M12.RWST r w s m (a, w)
x158 = M12.listen

x159 :: (Monad m) => (w -> b) -> M12.RWST r w s m a -> M12.RWST r w s m (a, b)
x159 = M12.listens

x160 :: (Monad m) => M12.RWST r w s m (a, w -> w) -> M12.RWST r w s m a
x160 = M12.pass

x161 :: (Monad m) => (w -> w) -> M12.RWST r w s m a -> M12.RWST r w s m a
x161 = M12.censor

x162 :: (Monoid w, Monad m) => (s -> (a,s)) -> M12.RWST r w s m a
x162 = M12.state

x163 :: (Monoid w, Monad m) => M12.RWST r w s m s
x163 = M12.get

x164 :: (Monoid w, Monad m) => s -> M12.RWST r w s m ()
x164 = M12.put

x165 :: (Monoid w, Monad m) => (s -> s) -> M12.RWST r w s m ()
x165 = M12.modify

x166 :: (Monoid w, Monad m) => (s -> a) -> M12.RWST r w s m a
x166 = M12.gets

x167 :: (Monoid w) => M2.CallCC m (a,s,w) (b,s,w) -> M2.CallCC (M12.RWST r w s m) a b
x167 = M12.liftCallCC

x168 :: (Monoid w) => M2.CallCC m (a,s,w) (b,s,w) -> M2.CallCC (M12.RWST r w s m) a b
x168 = M12.liftCallCC'

x169 :: M2.Catch e m (a,s,w) -> M2.Catch e (M12.RWST r w s m) a
x169 = M12.liftCatch

x170 :: (Monad m) => (r -> a) -> M13.ReaderT r m a
x170 = M13.reader

x171 :: M13.Reader r a -> r -> a
x171 = M13.runReader

x172 :: (a -> b) -> M13.Reader r a -> M13.Reader r b
x172 = M13.mapReader

x173 :: (r' -> r) -> M13.Reader r a -> M13.Reader r' a
x173 = M13.withReader

x174 :: (r -> m a) -> M13.ReaderT r m a
x174 = M13.ReaderT

x175 :: M13.ReaderT r m a -> r -> m a
x175 = M13.runReaderT

x176 :: (m a -> n b) -> M13.ReaderT r m a -> M13.ReaderT r n b
x176 = M13.mapReaderT

x177 :: (r' -> r) -> M13.ReaderT r m a -> M13.ReaderT r' m a
x177 = M13.withReaderT

x178 :: (Monad m) => M13.ReaderT r m r
x178 = M13.ask

x179 :: (r -> r) -> M13.ReaderT r m a -> M13.ReaderT r m a
x179 = M13.local

x180 :: (Monad m) => (r -> a) -> M13.ReaderT r m a
x180 = M13.asks

x181 :: M2.CallCC m a b -> M2.CallCC (M13.ReaderT r m) a b
x181 = M13.liftCallCC

x182 :: M2.Catch e m a -> M2.Catch e (M13.ReaderT r m) a
x182 = M13.liftCatch

x183 :: ((a -> r) -> a) -> M14.Select r a
x183 = M14.select

x184 :: M14.Select r a -> (a -> r) -> a
x184 = M14.runSelect

x185 :: (a -> a) -> M14.Select r a -> M14.Select r a
x185 = M14.mapSelect

x186 :: ((a -> m r) -> m a) -> M14.SelectT r m a
x186 = M14.SelectT

x187 :: M14.SelectT r m a -> (a -> m r) -> m a
x187 = M14.runSelectT

x188 :: (m a -> m a) -> M14.SelectT r m a -> M14.SelectT r m a
x188 = M14.mapSelectT

x189 :: (Monad m) => M14.SelectT r m a -> ContT r m a
x189 = M14.selectToContT

x190 :: (Monad m) => (s -> (a, s)) -> M16.StateT s m a
x190 = M16.state

x191 :: M16.State s a -> s -> (a, s)
x191 = M16.runState

x192 :: M16.State s a -> s -> a
x192 = M16.evalState

x193 :: M16.State s a -> s -> s
x193 = M16.execState

x194 :: ((a, s) -> (b, s)) -> M16.State s a -> M16.State s b
x194 = M16.mapState

x195 :: (s -> s) -> M16.State s a -> M16.State s a
x195 = M16.withState

x196 :: (s -> m (a, s)) -> M16.StateT s m a
x196 = M16.StateT

x197 :: M16.StateT s m a -> s -> m (a, s)
x197 = M16.runStateT

x198 :: (Monad m) => M16.StateT s m a -> s -> m a
x198 = M16.evalStateT

x199 :: (Monad m) => M16.StateT s m a -> s -> m s
x199 = M16.execStateT

x200 :: (m (a, s) -> n (b, s)) -> M16.StateT s m a -> M16.StateT s n b
x200 = M16.mapStateT

x201 :: (s -> s) -> M16.StateT s m a -> M16.StateT s m a
x201 = M16.withStateT

x202 :: (Monad m) => M16.StateT s m s
x202 = M16.get

x203 :: (Monad m) => s -> M16.StateT s m ()
x203 = M16.put

x204 :: (Monad m) => (s -> s) -> M16.StateT s m ()
x204 = M16.modify

x205 :: (Monad m) => (s -> s) -> M16.StateT s m ()
x205 = M16.modify'

x206 :: (Monad m) => (s -> m s) -> M16.StateT s m ()
x206 = M16.modifyM

x207 :: (Monad m) => (s -> a) -> M16.StateT s m a
x207 = M16.gets

x208 :: M2.CallCC m (a,s) (b,s) -> M2.CallCC (M16.StateT s m) a b
x208 = M16.liftCallCC

x209 :: M2.CallCC m (a,s) (b,s) -> M2.CallCC (M16.StateT s m) a b
x209 = M16.liftCallCC'

x210 :: M2.Catch e m (a,s) -> M2.Catch e (M16.StateT s m) a
x210 = M16.liftCatch

x211 :: (Monad m) => M2.Listen w m (a,s) -> M2.Listen w (M16.StateT s m) a
x211 = M16.liftListen

x212 :: (Monad m) => M2.Pass w m (a,s) -> M2.Pass w (M16.StateT s m) a
x212 = M16.liftPass

x213 :: (Monad m) => (s -> (a, s)) -> M17.StateT s m a
x213 = M17.state

x214 :: M17.State s a -> s -> (a, s)
x214 = M17.runState

x215 :: M17.State s a -> s -> a
x215 = M17.evalState

x216 :: M17.State s a -> s -> s
x216 = M17.execState

x217 :: ((a, s) -> (b, s)) -> M17.State s a -> M17.State s b
x217 = M17.mapState

x218 :: (s -> s) -> M17.State s a -> M17.State s a
x218 = M17.withState

x219 :: (s -> m (a, s)) -> M17.StateT s m a
x219 = M17.StateT

x220 :: M17.StateT s m a -> s -> m (a, s)
x220 = M17.runStateT

x221 :: (Monad m) => M17.StateT s m a -> s -> m a
x221 = M17.evalStateT

x222 :: (Monad m) => M17.StateT s m a -> s -> m s
x222 = M17.execStateT

x223 :: (m (a, s) -> n (b, s)) -> M17.StateT s m a -> M17.StateT s n b
x223 = M17.mapStateT

x224 :: (s -> s) -> M17.StateT s m a -> M17.StateT s m a
x224 = M17.withStateT

x225 :: (Monad m) => M17.StateT s m s
x225 = M17.get

x226 :: (Monad m) => s -> M17.StateT s m ()
x226 = M17.put

x227 :: (Monad m) => (s -> s) -> M17.StateT s m ()
x227 = M17.modify

x228 :: (Monad m) => (s -> s) -> M17.StateT s m ()
x228 = M17.modify'

x229 :: (Monad m) => (s -> m s) -> M17.StateT s m ()
x229 = M17.modifyM

x230 :: (Monad m) => (s -> a) -> M17.StateT s m a
x230 = M17.gets

x231 :: M2.CallCC m (a,s) (b,s) -> M2.CallCC (M17.StateT s m) a b
x231 = M17.liftCallCC

x232 :: M2.CallCC m (a,s) (b,s) -> M2.CallCC (M17.StateT s m) a b
x232 = M17.liftCallCC'

x233 :: M2.Catch e m (a,s) -> M2.Catch e (M17.StateT s m) a
x233 = M17.liftCatch

x234 :: (Monad m) => M2.Listen w m (a,s) -> M2.Listen w (M17.StateT s m) a
x234 = M17.liftListen

x235 :: (Monad m) => M2.Pass w m (a,s) -> M2.Pass w (M17.StateT s m) a
x235 = M17.liftPass

x236 :: (Monoid w, Monad m) => (a, w) -> M19.WriterT w m a
x236 = M19.writer

x237 :: (Monoid w) => M19.Writer w a -> (a, w)
x237 = M19.runWriter

x238 :: (Monoid w) => M19.Writer w a -> w
x238 = M19.execWriter

x239 :: (Monoid w, Monoid w') => ((a, w) -> (b, w')) -> M19.Writer w a -> M19.Writer w' b
x239 = M19.mapWriter

x240 :: (Functor m, Monoid w) => m (a, w) -> M19.WriterT w m a
x240 = M19.writerT

x241 :: (Monoid w) => M19.WriterT w m a -> m (a, w)
x241 = M19.runWriterT

x242 :: (Monad m, Monoid w) => M19.WriterT w m a -> m w
x242 = M19.execWriterT

x243 :: (Monad n, Monoid w, Monoid w') => (m (a, w) -> n (b, w')) -> M19.WriterT w m a -> M19.WriterT w' n b
x243 = M19.mapWriterT

x244 :: (Monoid w, Monad m) => w -> M19.WriterT w m ()
x244 = M19.tell

x245 :: (Monoid w, Monad m) => M19.WriterT w m a -> M19.WriterT w m (a, w)
x245 = M19.listen

x246 :: (Monoid w, Monad m) => (w -> b) -> M19.WriterT w m a -> M19.WriterT w m (a, b)
x246 = M19.listens

x247 :: (Monoid w, Monoid w', Monad m) => M19.WriterT w m (a, w -> w') -> M19.WriterT w' m a
x247 = M19.pass

x248 :: (Monoid w, Monad m) => (w -> w) -> M19.WriterT w m a -> M19.WriterT w m a
x248 = M19.censor

x249 :: M2.CallCC m (a, w) (b, w) -> M2.CallCC (M19.WriterT w m) a b
x249 = M19.liftCallCC

x250 :: M2.Catch e m (a, w) -> M2.Catch e (M19.WriterT w m) a
x250 = M19.liftCatch

x251 :: (Monad m) => (a, w) -> M20.WriterT w m a
x251 = M20.writer

x252 :: M20.Writer w a -> (a, w)
x252 = M20.runWriter

x253 :: M20.Writer w a -> w
x253 = M20.execWriter

x254 :: ((a, w) -> (b, w')) -> M20.Writer w a -> M20.Writer w' b
x254 = M20.mapWriter

x255 :: m (a, w) -> M20.WriterT w m a
x255 = M20.WriterT

x256 :: M20.WriterT w m a -> m (a, w)
x256 = M20.runWriterT

x257 :: (Monad m) => M20.WriterT w m a -> m w
x257 = M20.execWriterT

x258 :: (m (a, w) -> n (b, w')) -> M20.WriterT w m a -> M20.WriterT w' n b
x258 = M20.mapWriterT

x259 :: (Monad m) => w -> M20.WriterT w m ()
x259 = M20.tell

x260 :: (Monad m) => M20.WriterT w m a -> M20.WriterT w m (a, w)
x260 = M20.listen

x261 :: (Monad m) => (w -> b) -> M20.WriterT w m a -> M20.WriterT w m (a, b)
x261 = M20.listens

x262 :: (Monad m) => M20.WriterT w m (a, w -> w) -> M20.WriterT w m a
x262 = M20.pass

x263 :: (Monad m) => (w -> w) -> M20.WriterT w m a -> M20.WriterT w m a
x263 = M20.censor

x264 :: (Monoid w) => M2.CallCC m (a,w) (b,w) -> M2.CallCC (M20.WriterT w m) a b
x264 = M20.liftCallCC

x265 :: M2.Catch e m (a,w) -> M2.Catch e (M20.WriterT w m) a
x265 = M20.liftCatch

x266 :: (Monad m) => (a, w) -> M21.WriterT w m a
x266 = M21.writer

x267 :: M21.Writer w a -> (a, w)
x267 = M21.runWriter

x268 :: M21.Writer w a -> w
x268 = M21.execWriter

x269 :: ((a, w) -> (b, w')) -> M21.Writer w a -> M21.Writer w' b
x269 = M21.mapWriter

x270 :: m (a, w) -> M21.WriterT w m a
x270 = M21.WriterT

x271 :: M21.WriterT w m a -> m (a, w)
x271 = M21.runWriterT

x272 :: (Monad m) => M21.WriterT w m a -> m w
x272 = M21.execWriterT

x273 :: (m (a, w) -> n (b, w')) -> M21.WriterT w m a -> M21.WriterT w' n b
x273 = M21.mapWriterT

x274 :: (Monad m) => w -> M21.WriterT w m ()
x274 = M21.tell

x275 :: (Monad m) => M21.WriterT w m a -> M21.WriterT w m (a, w)
x275 = M21.listen

x276 :: (Monad m) => (w -> b) -> M21.WriterT w m a -> M21.WriterT w m (a, b)
x276 = M21.listens

x277 :: (Monad m) => M21.WriterT w m (a, w -> w) -> M21.WriterT w m a
x277 = M21.pass

x278 :: (Monad m) => (w -> w) -> M21.WriterT w m a -> M21.WriterT w m a
x278 = M21.censor

x279 :: (Monoid w) => M2.CallCC m (a,w) (b,w) -> M2.CallCC (M21.WriterT w m) a b
x279 = M21.liftCallCC

x280 :: M2.Catch e m (a,w) -> M2.Catch e (M21.WriterT w m) a
x280 = M21.liftCatch

x281 :: a -> M22.Constant a b
x281 = M22.Constant

x282 :: M22.Constant a b -> a
x282 = M22.getConstant

x283 :: f a -> M23.Reverse f a
x283 = M23.Reverse

x284 :: M23.Reverse f a -> f a
x284 = M23.getReverse

x285 :: M24.Contravariant f => (a1 -> a) -> f a -> f a1
x285 = M24.contramap

x286 :: M24.Contravariant f => b -> f b -> f a
x286 = (M24.>$)

x287 :: (Functor f, M24.Contravariant f) => f a -> f b
x287 = M24.phantom

x288 :: M24.Contravariant f => (a -> b) -> f b -> f a
x288 = (M24.>$<)

x289 :: M24.Contravariant f => f b -> (a -> b) -> f a
x289 = (M24.>$$<)

x290 :: M24.Contravariant f => f b -> b -> f a
x290 = (M24.$<)

x291 :: (a -> Bool) -> M24.Predicate a
x291 = M24.Predicate

x292 :: M24.Predicate a -> a -> Bool
x292 = M24.getPredicate

x293 :: (a -> a -> Ordering) -> M24.Comparison a
x293 = M24.Comparison

x294 :: M24.Comparison a -> a -> a -> Ordering
x294 = M24.getComparison

x295 :: Ord a => M24.Comparison a
x295 = M24.defaultComparison

x296 :: (a -> a -> Bool) -> M24.Equivalence a
x296 = M24.Equivalence

x297 :: M24.Equivalence a -> a -> a -> Bool
x297 = M24.getEquivalence

x298 :: Eq a => M24.Equivalence a
x298 = M24.defaultEquivalence

x299 :: M24.Comparison a -> M24.Equivalence a
x299 = M24.comparisonEquivalence

x300 :: (b -> a) -> M24.Op a b
x300 = M24.Op

x301 :: M24.Op a b -> b -> a
x301 = M24.getOp

main :: IO ()
main = print (length (M1.runErrors (M1.Pure 'a')))
