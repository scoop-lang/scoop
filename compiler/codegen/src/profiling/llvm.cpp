#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/ProfileSummary.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/ProfileData/InstrProfReader.h"
#include "llvm/Support/Error.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Transforms/Instrumentation/InstrProfiling.h"

extern "C" void scoop_lower_profile_counters(LLVMModuleRef module,
                                             LLVMTargetMachineRef target) {
  auto *ir = llvm::unwrap(module);
  // Scoop links compiler-rt explicitly and owns its initialization and flush.
  // The declaration tells InstrProfiling not to emit a per-module hook body.
  ir->getOrInsertGlobal("__llvm_profile_runtime",
                        llvm::Type::getInt32Ty(ir->getContext()));
  auto *machine = reinterpret_cast<llvm::TargetMachine *>(target);
  llvm::LoopAnalysisManager loops;
  llvm::FunctionAnalysisManager functions;
  llvm::CGSCCAnalysisManager callGraph;
  llvm::ModuleAnalysisManager modules;
  llvm::PassBuilder builder(machine);
  builder.registerModuleAnalyses(modules);
  builder.registerCGSCCAnalyses(callGraph);
  builder.registerFunctionAnalyses(functions);
  builder.registerLoopAnalyses(loops);
  builder.crossRegisterProxies(loops, functions, callGraph, modules);

  llvm::InstrProfOptions options;
  options.Atomic = true;
  llvm::ModulePassManager passes;
  passes.addPass(llvm::InstrProfilingLoweringPass(options));
  passes.run(*ir, modules);
  // compiler-rt records a scalar and never enters the Scoop runtime or GC.
  if (auto *memop = ir->getFunction("__llvm_profile_instrument_memop"))
    memop->addFnAttr("gc-leaf-function");
}

extern "C" void scoop_set_entry_count(LLVMValueRef function, uint64_t count) {
  llvm::unwrap<llvm::Function>(function)->setEntryCount(count);
}

// LLVM carries loop IDs through CFG simplification. The private option is only
// a profitability preference for Scoop's bounded reference-read analysis.
static constexpr llvm::StringLiteral ReferenceUnroll =
    "scoop.loop.reference_unroll";

extern "C" void scoop_set_reference_unroll(LLVMValueRef value,
                                           uint32_t factor) {
  auto *branch = llvm::unwrap<llvm::BranchInst>(value);
  auto &ctx = branch->getContext();
  auto *number = llvm::ConstantInt::get(llvm::Type::getInt32Ty(ctx), factor);
  auto *option =
      llvm::MDNode::get(ctx, {llvm::MDString::get(ctx, ReferenceUnroll),
                              llvm::ConstantAsMetadata::get(number)});
  auto *id = llvm::MDNode::getDistinct(ctx, {nullptr, option});
  id->replaceOperandWith(0, id);
  branch->setMetadata(llvm::LLVMContext::MD_loop, id);
}

extern "C" uint32_t scoop_get_reference_unroll(LLVMValueRef value) {
  auto *branch = llvm::unwrap<llvm::BranchInst>(value);
  auto *id = branch->getMetadata(llvm::LLVMContext::MD_loop);
  if (!id)
    return 0;
  auto *option = llvm::findOptionMDForLoopID(id, ReferenceUnroll);
  if (!option || option->getNumOperands() != 2)
    return 0;
  auto *number = llvm::mdconst::dyn_extract_or_null<llvm::ConstantInt>(
      option->getOperand(1));
  return number && number->getBitWidth() == 32 ? number->getZExtValue() : 0;
}

struct ScoopBlockPercentile {
  uint32_t cutoff;
  uint64_t minCount;
  uint64_t blocks;
};

extern "C" void scoop_set_profile_summary(
    LLVMModuleRef module, uint64_t total, uint64_t maxCount,
    uint64_t maxInternal, uint64_t maxFunction, uint32_t blocks,
    uint32_t functions, bool partial, const ScoopBlockPercentile *entries,
    size_t size) {
  llvm::SummaryEntryVector detailed;
  detailed.reserve(size);
  for (const auto &entry : llvm::ArrayRef(entries, size))
    detailed.emplace_back(entry.cutoff, entry.minCount, entry.blocks);
  llvm::ProfileSummary summary(llvm::ProfileSummary::PSK_Instr, detailed, total,
                               maxCount, maxInternal, maxFunction, blocks,
                               functions, partial);
  auto *ir = llvm::unwrap(module);
  ir->setProfileSummary(summary.getMD(ir->getContext()), summary.getKind());
}

using ScoopProfileRecordSink = void (*)(void *, const char *, size_t, uint64_t,
                                        const uint64_t *, size_t);

using ScoopMemSizeSink = void (*)(void *, const InstrProfValueData *, size_t);

extern "C" char *scoop_read_indexed_profile(const char *data, size_t size,
                                            void *context,
                                            ScoopProfileRecordSink sink,
                                            ScoopMemSizeSink sizes) {
  // The Rust caller owns these bytes until this synchronous call returns.
  auto buffer = llvm::MemoryBuffer::getMemBuffer(llvm::StringRef(data, size),
                                                 "Scoop profile", false);
  auto expected = llvm::IndexedInstrProfReader::create(std::move(buffer));
  if (!expected)
    return LLVMCreateMessage(llvm::toString(expected.takeError()).c_str());
  auto &reader = **expected;
  for (const auto &record : reader) {
    sink(context, record.Name.data(), record.Name.size(), record.Hash,
         record.Counts.data(), record.Counts.size());
    for (uint32_t i = 0; i < record.getNumValueSites(llvm::IPVK_MemOPSize);
         ++i) {
      auto bins = record.getValueArrayForSite(llvm::IPVK_MemOPSize, i);
      sizes(context, bins.data(), bins.size());
    }
  }
  if (auto error = reader.getError())
    return LLVMCreateMessage(llvm::toString(std::move(error)).c_str());
  return nullptr;
}
