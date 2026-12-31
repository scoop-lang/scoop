// Capture the target's final STATEPOINT instructions during object emission.
#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"
#include "llvm/Analysis/RuntimeLibcallInfo.h"
#include "llvm/Analysis/TargetLibraryInfo.h"
#include "llvm/CodeGen/AsmPrinter.h"
#include "llvm/CodeGen/AsmPrinterHandler.h"
#include "llvm/CodeGen/MachineFunction.h"
#include "llvm/CodeGen/MachineModuleInfo.h"
#include "llvm/CodeGen/Passes.h"
#include "llvm/CodeGen/StackMaps.h"
#include "llvm/CodeGen/TargetOpcodes.h"
#include "llvm/CodeGen/TargetPassConfig.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/ReplaceConstant.h"
#include "llvm/IR/Module.h"
#include "llvm/MC/MCStreamer.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/RegisterTargetPassConfigCallback.h"
#include "llvm/Target/TargetMachine.h"

using namespace llvm;

namespace {
using RecordSite = void (*)(void *, LLVMValueRef, uint64_t);

// The MSVC backend normally assumes all data addresses fit in a signed
// RIP displacement. An independently produced SLIB cannot know which of
// those definitions the final link will import. Use local pointer constants
// (the equivalent of MinGW .refptr) so only ADDR64 data needs rebinding.
static void indirectExternalData(Function &F) {
  Module &M = *F.getParent();
  SmallVector<Constant *> Globals;
  for (GlobalVariable &G : M.globals())
    if (G.isDeclaration() && !G.isThreadLocal() && !G.use_empty())
      Globals.push_back(&G);
  convertUsersOfConstantsToInstructions(Globals, &F);
  IRBuilder<> Builder(&*F.getEntryBlock().getFirstInsertionPt());
  for (Constant *G : Globals) {
    SmallVector<Use *> Uses;
    for (Use &U : G->uses())
      if (auto *I = dyn_cast<Instruction>(U.getUser()); I && I->getFunction() == &F)
        Uses.push_back(&U);
    if (Uses.empty())
      continue;
    auto *Slot = new GlobalVariable(M, G->getType(), true,
                                    GlobalValue::PrivateLinkage, G, "scoop.refptr");
    Slot->setExternallyInitialized(true);
    auto *Address = Builder.CreateLoad(G->getType(), Slot);
    for (Use *U : Uses)
      U->set(Address);
  }
}

class CallableSites final : public AsmPrinterHandler {
  Function &Owner;
  GlobalVariable *Map;
  void *Output;
  RecordSite Record;
  bool HasSites = false;

public:
  CallableSites(Function &Owner, GlobalVariable *Map, void *Output,
                RecordSite Record)
      : Owner(Owner), Map(Map), Output(Output), Record(Record) {}

  void beginInstruction(const MachineInstr *MI) override {
    if (MI->getOpcode() == TargetOpcode::STATEPOINT) {
      auto &F = MI->getMF()->getFunction();
      Record(Output, wrap(&F), StatepointOpers(MI).getID());
      if (&F == &Owner)
        HasSites = true;
    }
  }

  void endFunction(const MachineFunction *MF) override {
    if (&MF->getFunction() == &Owner && !HasSites && Map) {
      // The callable descriptor is emitted with the globals after this body.
      // Its provisional reference must disappear with the last machine site.
      Map->replaceAllUsesWith(ConstantPointerNull::get(Map->getType()));
      Map->eraseFromParent();
      Map = nullptr;
    }
  }

  void beginFunction(const MachineFunction *) override {}
  void endModule() override {}
};
} // namespace

extern "C" LLVMMemoryBufferRef
scoop_emit_callable_object(LLVMTargetMachineRef Target, LLVMModuleRef Module,
                           LLVMValueRef Owner, LLVMValueRef Map, void *Output,
                           RecordSite Record, char **ErrorMessage) {
  auto &TM = *reinterpret_cast<TargetMachine *>(Target);
  auto &M = *unwrap(Module);
  M.setDataLayout(TM.createDataLayout());
  if (TM.getTargetTriple().isWindowsMSVCEnvironment())
    indirectExternalData(*unwrap<Function>(Owner));
  SmallVector<char, 0> Bytes;
  raw_svector_ostream Stream(Bytes);
  legacy::PassManager PM;

  // Use LLVM 23.1's standard target pipeline. Construct its AsmPrinter here
  // so the site observer sees exactly the instructions this printer emits.
  auto *Config = TM.createPassConfig(PM);
  Config->setDisableVerify(true);
  PM.add(Config);
  auto *MMI = new MachineModuleInfoWrapperPass(&TM);
  PM.add(MMI);
  const auto &Opts = TM.Options;
  PM.add(new TargetLibraryInfoWrapperPass(
      TargetLibraryInfoImpl(TM.getTargetTriple(), Opts.VecLib)));
  PM.add(new RuntimeLibraryInfoWrapper(
      TM.getTargetTriple(), Opts.ExceptionModel, Opts.FloatABIType,
      Opts.EABIVersion, Opts.MCOptions.ABIName, Opts.VecLib));
  invokeGlobalTargetPassConfigCallbacks(TM, PM, Config);
  if (Config->addISelPasses()) {
    *ErrorMessage = LLVMCreateMessage("target cannot select instructions");
    return nullptr;
  }
  Config->addMachinePasses();
  Config->setInitialized();

  auto Streamer = TM.createMCStreamer(
      Stream, nullptr, CodeGenFileType::ObjectFile, MMI->getMMI().getContext());
  if (!Streamer) {
    *ErrorMessage = LLVMCreateMessage(toString(Streamer.takeError()).c_str());
    return nullptr;
  }
  auto *Printer = TM.getTarget().createAsmPrinter(TM, std::move(*Streamer));
  if (!Printer) {
    *ErrorMessage = LLVMCreateMessage("target cannot emit an object");
    return nullptr;
  }
  Printer->addAsmPrinterHandler(std::make_unique<CallableSites>(
      *unwrap<Function>(Owner), Map ? unwrap<GlobalVariable>(Map) : nullptr,
      Output, Record));
  PM.add(Printer);
  PM.add(createFreeMachineFunctionPass());
  PM.run(M);
  return LLVMCreateMemoryBufferWithMemoryRangeCopy(Bytes.data(), Bytes.size(),
                                                   "scoop callable");
}
