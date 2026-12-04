// LLVM's statepoint operand bundles and relocation indices refer to one
// another. Edit them together after RS4GC, when actual continuation uses are
// known.
#include "llvm/ADT/SmallPtrSet.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Statepoint.h"

using namespace llvm;

static size_t finishRoots(GCStatepointInst &site, bool explicitCallSlots,
                          SmallVectorImpl<AllocaInst *> &slots) {
  auto relocations = site.getGCRelocates();
  SmallPtrSet<Value *, 8> roots, continued, derivedInputs;
  for (auto *relocation : relocations) {
    auto *value = relocation->getDerivedPtr();
    roots.insert(value);
    if (!relocation->use_empty())
      continued.insert(value);
    if (relocation->getBasePtr() != value) {
      derivedInputs.insert(value);
      derivedInputs.insert(relocation->getBasePtr());
    }
  }

  IRBuilder<> before(&site);
  bool useSlots = explicitCallSlots && isa<CallInst>(site) &&
                  !site.getOperandBundle(LLVMContext::OB_deopt);
  SmallPtrSet<Value *, 4> stored;
  SmallVector<std::pair<unsigned, AllocaInst *>, 4> replacements;
  for (auto *original : relocations) {
    auto *relocation = const_cast<GCRelocateInst *>(original);
    if (!relocation->use_empty())
      continue;
    auto *value = relocation->getDerivedPtr();
    if (!continued.contains(value)) {
      // Only ordinary, direct pointer arguments with an independent object
      // base can use a single explicit slot. Other roots retain LLVM's spill.
      if (!useSlots || derivedInputs.contains(value) ||
          !llvm::is_contained(site.actual_args(), value)) {
        auto *fakeUse = Intrinsic::getOrInsertDeclaration(site.getModule(),
                                                          Intrinsic::fake_use);
        IRBuilder<>(relocation->getNextNode())
            .CreateCall(fakeUse, {relocation});
        continue;
      }
      if (stored.insert(value).second) {
        auto index = replacements.size();
        if (index == slots.size()) {
          IRBuilder<> entry(
              &*site.getFunction()->getEntryBlock().getFirstInsertionPt());
          slots.push_back(
              entry.CreateAlloca(value->getType(), nullptr, "call.root"));
        }
        before.CreateStore(value, slots[index]);
        const Use &operand =
            site.gc_live_begin()[relocation->getDerivedPtrIndex()];
        replacements.emplace_back(operand.getOperandNo(), slots[index]);
      }
    }
    relocation->eraseFromParent();
  }
  // Read all original indices before changing the gc-live bundle.
  for (auto [operand, slot] : replacements)
    site.setOperand(operand, slot);
  return roots.size();
}

extern "C" void
scoop_finalize_statepoint_roots(LLVMModuleRef module, bool explicitCallSlots,
                                void *output,
                                void (*record)(void *, uint64_t, size_t)) {
  for (auto &function : *unwrap(module)) {
    SmallVector<AllocaInst *, 4> slots;
    for (auto &block : function)
      for (auto &instruction : block)
        if (auto *site = dyn_cast<GCStatepointInst>(&instruction))
          record(output, site->getID(),
                 finishRoots(*site, explicitCallSlots, slots));
  }
}
