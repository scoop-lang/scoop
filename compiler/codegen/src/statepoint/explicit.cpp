// Consume the same RS4GC liveness used for stack maps. A collecting call
// publishes one frame, including on the slow side of an allocation or poll.
#include "llvm-c/Core.h"
#include "llvm/ADT/SmallBitVector.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/ReplaceConstant.h"
#include "llvm/IR/Statepoint.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Transforms/Utils/BasicBlockUtils.h"
#include "llvm/Transforms/Utils/Cloning.h"

using namespace llvm;
namespace {
struct ExplicitCalls {
  Module &M;
  LLVMContext &C;
  IRBuilder<> B;
  PointerType *Ptr, *Ref;
  StructType *Frame, *Regions;
  GlobalVariable *Pending = nullptr;
  AllocaInst *Storage = nullptr;
  const bool UseTLS;
  ExplicitCalls(Module &Mod, bool UseTLS)
      : M(Mod), C(Mod.getContext()), B(C), UseTLS(UseTLS) {
    Ptr = B.getPtrTy();
    Ref = B.getPtrTy(1);
    Frame = StructType::get(C, {Ptr, Ptr, B.getInt64Ty()});
    Regions = StructType::get(C, {Ptr, B.getInt64Ty()});
  }

  GlobalVariable *pending() {
    if (!Pending) {
      Pending = new GlobalVariable(M, Ptr, false, GlobalValue::ExternalLinkage,
                                   nullptr, "scoop_eh_pending");
      Pending->setThreadLocal(UseTLS);
    }
    return Pending;
  }
  void propagate(Function &F) {
    if (F.getReturnType()->isVoidTy())
      B.CreateRetVoid();
    else
      B.CreateRet(Constant::getNullValue(F.getReturnType()));
  }
  // Invokes already have both control-flow edges. Calls with no local
  // handler forward a pending record to their caller before using the result.
  void check(CallInst *Call, BasicBlock *Normal, BasicBlock *Unwind) {
    auto *F = Call->getFunction();
    auto *Value = B.CreateLoad(Ptr, pending(), "pending");
    if (!Unwind) {
      Unwind = BasicBlock::Create(C, "propagate", F);
      IRBuilderBase::InsertPointGuard guard(B);
      B.SetInsertPoint(Unwind);
      propagate(*F);
    }
    B.CreateCondBr(B.CreateIsNull(Value), Normal, Unwind);
  }
  bool lower(GCStatepointInst &S) {
    auto *Invoke = dyn_cast<InvokeInst>(&S);
    B.SetInsertPoint(&S);
    SmallVector<Value *> Args, Slots;
    SmallVector<AttributeSet> Attrs;
    for (auto &U : S.actual_args()) {
      Attrs.push_back(S.getAttributes().getParamAttrs(
          GCStatepointInst::CallArgsBeginPos + Args.size()));
      Args.push_back(U.get());
    }
    // Interior pointers must never be handed to the collector. Preserve their
    // displacement across the call and apply it to the relocated object.
    SmallBitVector Derived(S.gc_live_end() - S.gc_live_begin());
    SmallVector<std::pair<GCRelocateInst *, Value *>> Relocations;
    for (auto *U : S.users()) {
      if (auto *R = dyn_cast<GCRelocateInst>(U)) {
        if (R->getType() != Ref)
          return false;
        Value *Offset = nullptr;
        if (R->getBasePtr() != R->getDerivedPtr()) {
          auto *Word = M.getDataLayout().getIntPtrType(Ref);
          Offset = B.CreateSub(B.CreatePtrToInt(R->getDerivedPtr(), Word),
                               B.CreatePtrToInt(R->getBasePtr(), Word));
          Derived.set(R->getDerivedPtrIndex());
        }
        Relocations.emplace_back(R, Offset);
      }
    }
    bool publish = !S.gc_live().empty() || !S.deopt_operands().empty();
    if (publish) {
      auto *Header = B.CreateStructGEP(Frame, Storage, 0);
      Value *Entries = ConstantPointerNull::get(Ptr);
      Value *Count;
      if (!S.deopt_operands().empty()) {
        if (!S.gc_live().empty() || S.deopt_end() - S.deopt_begin() != 1)
          return false;
        auto *Table = S.deopt_begin()->get();
        Entries = B.CreateLoad(Ptr, B.CreateStructGEP(Regions, Table, 0));
        Count =
            B.CreateLoad(B.getInt64Ty(), B.CreateStructGEP(Regions, Table, 1));
      } else {
        auto *Base = B.CreateConstGEP1_32(Frame, Storage, 1);
        unsigned N = 0;
        for (auto &U : S.gc_live()) {
          if (U->getType() != Ref)
            return false;
          if (Derived.test(Slots.size())) {
            Slots.push_back(nullptr);
            continue;
          }
          auto *Slot = B.CreateConstGEP1_32(Ref, Base, N++);
          B.CreateStore(U.get(), Slot);
          Slots.push_back(Slot);
        }
        Count = B.getInt64(N);
      }
      auto Push =
          M.getOrInsertFunction("scoop_rt_push_caller_roots", B.getVoidTy(),
                                Ptr, Ptr, B.getInt64Ty());
      B.CreateCall(Push, {Header, Entries, Count});
    }
    auto *Ty = cast<FunctionType>(
        S.getParamElementType(GCStatepointInst::CalledFunctionPos));
    auto *Call = B.CreateCall(Ty, S.getActualCalledOperand(), Args);
    Call->setCallingConv(S.getCallingConv());
    Call->setDebugLoc(S.getDebugLoc());
    AttributeSet Ret;
    SmallVector<Instruction *> Old;
    for (auto [R, Offset] : Relocations) {
      auto Index = R->getBasePtrIndex();
      if (Index >= Slots.size() || !Slots[Index])
        return false;
      if (!R->use_empty()) {
        Value *Moved = B.CreateLoad(Ref, Slots[Index], "moved");
        if (Offset)
          Moved = B.CreateGEP(B.getInt8Ty(), Moved, Offset);
        R->replaceAllUsesWith(Moved);
      }
      R->eraseFromParent();
    }
    for (auto *U : S.users()) {
      if (auto *R = dyn_cast<GCResultInst>(U)) {
        Ret = R->getAttributes().getRetAttrs();
        R->replaceAllUsesWith(Call);
      } else
        return false;
      Old.push_back(cast<Instruction>(U));
    }
    Call->setAttributes(AttributeList::get(C, {}, Ret, Attrs));
    for (auto *I : Old)
      I->eraseFromParent();
    if (publish) {
      auto Pop = M.getOrInsertFunction("scoop_rt_pop_caller_roots",
                                       B.getVoidTy(), Ptr);
      B.CreateCall(Pop, {Storage});
    }
    if (Invoke)
      check(Call, Invoke->getNormalDest(), Invoke->getUnwindDest());
    else if (!S.doesNotThrow()) {
      auto *Next = S.getParent()->splitBasicBlock(&S, "continue");
      auto *Branch = Call->getParent()->getTerminator();
      B.SetInsertPoint(Branch);
      check(Call, Next, nullptr);
      Branch->eraseFromParent();
    }
    S.eraseFromParent();
    return true;
  }

  bool lowerFunction(Function &F) {
    SmallVector<GCStatepointInst *> Sites;
    SmallVector<Instruction *> Exceptional;
    size_t MaxRoots = 0;
    bool HasFrame = false;
    for (auto &I : instructions(F)) {
      if (auto *S = dyn_cast<GCStatepointInst>(&I)) {
        Sites.push_back(S);
        MaxRoots = std::max(MaxRoots, static_cast<size_t>(S->gc_live_end() -
                                                          S->gc_live_begin()));
        HasFrame |= !S->deopt_operands().empty();
      } else if (isa<InvokeInst, LandingPadInst, ResumeInst>(I))
        Exceptional.push_back(&I);
      else if (auto *Call = dyn_cast<CallInst>(&I)) {
        auto *Target = Call->getCalledFunction();
        if (Target && (Target->getName() == "scoop_rt_throw" ||
                       Target->getName() == "scoop_rt_rethrow"))
          Exceptional.push_back(Call);
      }
    }
    if (MaxRoots || HasFrame) {
      B.SetInsertPoint(&*F.getEntryBlock().getFirstInsertionPt());
      Storage = B.CreateAlloca(
          StructType::get(C, {Frame, ArrayType::get(Ref, MaxRoots)}), nullptr,
          "root.frame");
    }
    for (auto *S : Sites)
      if (!lower(*S))
        return false;
    for (auto *I : Exceptional) {
      B.SetInsertPoint(I);
      if (auto *II = dyn_cast<InvokeInst>(I)) {
        auto *Call = B.CreateCall(II->getFunctionType(), II->getCalledOperand(),
                                  SmallVector<Value *>(II->args()));
        Call->setCallingConv(II->getCallingConv());
        Call->setAttributes(II->getAttributes());
        Call->removeFnAttr(Attribute::NoReturn);
        II->replaceAllUsesWith(Call);
        check(Call, II->getNormalDest(), II->getUnwindDest());
      } else if (auto *L = dyn_cast<LandingPadInst>(I)) {
        auto *Raw = B.CreateLoad(Ptr, pending());
        B.CreateStore(ConstantPointerNull::get(Ptr), pending());
        L->replaceAllUsesWith(
            B.CreateInsertValue(Constant::getNullValue(L->getType()), Raw, 0));
      } else if (auto *R = dyn_cast<ResumeInst>(I)) {
        B.CreateStore(B.CreateExtractValue(R->getValue(), 0), pending());
        propagate(F);
      } else {
        auto *Call = cast<CallInst>(I);
        auto *Exit = Call->getNextNode();
        if (!isa_and_nonnull<UnreachableInst>(Exit))
          return false;
        Call->removeFnAttr(Attribute::NoReturn);
        B.SetInsertPoint(Exit);
        propagate(F);
        Exit->eraseFromParent();
        continue;
      }
      I->eraseFromParent();
    }
    F.setPersonalityFn(nullptr);
    F.clearGC();
    F.removeFnAttr(Attribute::NoReturn);
    return true;
  }
};

// A scan program consists of 64-bit words, including child addresses. A
// 32-bit object file can relocate only the low word of such an address.
void lowerData(Module &M, bool Wasm) {
  auto &C = M.getContext();
  auto *I32 = Type::getInt32Ty(C);
  // Sized symbols provide the end of an atom without an offset alias.
  for (auto &A : make_early_inc_range(M.aliases())) {
    if (Wasm && A.getName().starts_with("scoop$1$be$") && A.use_empty())
      A.eraseFromParent();
  }
  for (auto &G : make_early_inc_range(M.globals())) {
    if (Wasm)
      G.setThreadLocal(false);
    auto *Ty = G.getValueType();
    Constant *Init = G.hasInitializer() ? G.getInitializer() : nullptr;
    if (auto *Words = dyn_cast_or_null<ConstantArray>(Init);
        Words && Words->getType()->getElementType()->isIntegerTy(64)) {
      SmallVector<Constant *> Fields;
      bool Changed = false;
      for (auto &U : Words->operands()) {
        auto *Value = cast<Constant>(U.get());
        if (auto *E = dyn_cast<ConstantExpr>(Value);
            E && E->getOpcode() == Instruction::PtrToInt) {
          Fields.push_back(ConstantExpr::getPtrToInt(E->getOperand(0), I32));
          Fields.push_back(ConstantInt::get(I32, 0));
          Changed = true;
        } else
          Fields.push_back(Value);
      }
      if (Changed) {
        Init = ConstantStruct::getAnon(Fields, true);
        Ty = Init->getType();
      }
    }
    if (Ty == G.getValueType() && (!Wasm || G.getAddressSpace() == 0))
      continue;
    auto *Data =
        new GlobalVariable(M, Ty, G.isConstant(), G.getLinkage(), Init);
    Data->copyAttributesFrom(&G);
    Data->takeName(&G);
    Constant *Replacement = Data;
    if (Data->getType() != G.getType()) {
      // Metadata addresses of immortals already requested an AS0 pointer.
      // Resolve them directly rather than emitting a cast in a data relocation.
      SmallVector<ConstantExpr *> Casts;
      for (auto *User : G.users())
        if (auto *E = dyn_cast<ConstantExpr>(User);
            E && E->getOpcode() == Instruction::AddrSpaceCast &&
            E->getType() == Data->getType())
          Casts.push_back(E);
      for (auto *E : Casts)
        E->replaceAllUsesWith(Data);
      Replacement = ConstantExpr::getIntToPtr(
          ConstantExpr::getPtrToInt(Data, I32), G.getType());
    }
    G.replaceAllUsesWith(Replacement);
    G.eraseFromParent();
  }
}

// AS1 is a liveness marker until RS4GC, but denotes WebAssembly globals in
// instruction selection. Erase it from complete function signatures and
// aggregate types together, so later instruction combining cannot recreate
// an illegal load, store or address-space cast.
struct LinearTypes final : ValueMapTypeRemapper {
  Type *remapType(Type *T) override {
    if (auto *P = dyn_cast<PointerType>(T); P && P->getAddressSpace() == 1)
      return PointerType::get(T->getContext(), 0);
    if (auto *A = dyn_cast<ArrayType>(T))
      return ArrayType::get(remapType(A->getElementType()),
                            A->getNumElements());
    if (auto *V = dyn_cast<VectorType>(T))
      return VectorType::get(remapType(V->getElementType()),
                             V->getElementCount());
    SmallVector<Type *> Elements;
    if (auto *S = dyn_cast<StructType>(T); S && S->isLiteral()) {
      for (auto *E : S->elements())
        Elements.push_back(remapType(E));
      return StructType::get(T->getContext(), Elements, S->isPacked());
    }
    if (auto *F = dyn_cast<FunctionType>(T)) {
      for (auto *A : F->params())
        Elements.push_back(remapType(A));
      return FunctionType::get(remapType(F->getReturnType()), Elements,
                               F->isVarArg());
    }
    return T;
  }
};

bool linearMemory(Module &M) {
  SmallVector<Constant *> Globals;
  for (auto &G : M.globals())
    Globals.push_back(&G);
  convertUsersOfConstantsToInstructions(Globals);
  LinearTypes Types;
  ValueToValueMapTy Map;
  SmallVector<std::pair<Function *, Function *>> Functions;
  for (auto &F : make_early_inc_range(M)) {
    if (F.isDeclaration() && F.use_empty())
      continue;
    for (auto &I : make_early_inc_range(instructions(F))) {
      if (auto *T = dyn_cast<IntrinsicInst>(&I);
          T && T->getIntrinsicID() == Intrinsic::threadlocal_address) {
        I.replaceAllUsesWith(T->getArgOperand(0));
        I.eraseFromParent();
      }
    }
    auto *Ty = cast<FunctionType>(Types.remapType(F.getFunctionType()));
    if (F.isDeclaration() && Ty == F.getFunctionType())
      continue;
    if (F.isIntrinsic()) {
      SmallVector<Type *> Overloads;
      if (!Intrinsic::isSignatureValid(&F, Overloads))
        return false;
      for (auto &T : Overloads)
        T = Types.remapType(T);
      Map[&F] =
          Intrinsic::getOrInsertDeclaration(&M, F.getIntrinsicID(), Overloads);
      continue;
    }
    auto *New = Function::Create(Ty, F.getLinkage(), "", M);
    New->takeName(&F);
    New->copyAttributesFrom(&F);
    New->setCallingConv(F.getCallingConv());
    Map[&F] = New;
    for (auto &A : F.args())
      Map[&A] = New->getArg(A.getArgNo());
    Functions.emplace_back(&F, New);
  }
  for (auto [Old, New] : Functions) {
    if (Old->isDeclaration())
      continue;
    SmallVector<ReturnInst *> Returns;
    CloneFunctionInto(New, Old, Map, CloneFunctionChangeType::GlobalChanges,
                      Returns, "", nullptr, &Types);
    for (auto &I : make_early_inc_range(instructions(New))) {
      if (isa<AddrSpaceCastInst>(I) &&
          I.getType() == I.getOperand(0)->getType()) {
        I.replaceAllUsesWith(I.getOperand(0));
        I.eraseFromParent();
      }
    }
  }
  for (auto [Old, New] : Functions) {
    Old->replaceAllUsesWith(New);
    Old->eraseFromParent();
  }
  return true;
}
} // namespace

void scoop_lower_metadata_addresses(llvm::Module &M) {
  if (M.getDataLayout().getPointerSize() == 4)
    lowerData(M, M.getTargetTriple().isWasm());
}

extern "C" char *scoop_lower_explicit_frames(LLVMModuleRef module, bool wasm,
                                               bool useTLS) {
  auto &M = *unwrap(module);
  ExplicitCalls Lower(M, useTLS);
  for (auto &F : M) {
    if (F.isDeclaration()) {
      if (F.getName() == "scoop_rt_throw" || F.getName() == "scoop_rt_rethrow")
        F.removeFnAttr(Attribute::NoReturn);
      continue;
    }
    if (!Lower.lowerFunction(F))
      return LLVMCreateMessage(
          ("unrepresentable explicit frame in " + F.getName()).str().c_str());
  }
  if (M.getDataLayout().getPointerSize() == 4 || wasm)
    lowerData(M, wasm);
  if (wasm && !linearMemory(M))
    return LLVMCreateMessage("invalid intrinsic signature in Wasm linear memory lowering");
  std::string Msg;
  raw_string_ostream Out(Msg);
  if (verifyModule(M, &Out))
    return LLVMCreateMessage(Msg.c_str());
  return nullptr;
}
