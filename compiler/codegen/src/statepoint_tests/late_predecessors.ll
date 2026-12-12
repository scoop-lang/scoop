declare void @tick()
declare void @llvm.fake.use(...)
define i64 @f(ptr addrspace(1) %root, i64 %tag) #0 gc "statepoint-example" {
entry:
  %slot = alloca ptr addrspace(1), align 8
  %missing = icmp ne i64 %tag, 0
  %never = icmp eq i64 1, 0
  br i1 %never, label %unguarded, label %test
test:
  br i1 %missing, label %outside, label %guard
guard:
  br label %pass
unguarded:
  br label %pass
pass:
  br i1 %missing, label %failure, label %success
success:
  call void @tick() #1
  call void (...) @llvm.fake.use(ptr addrspace(1) %root), !scoop.statepoint-root-identity !0
  store volatile ptr addrspace(1) %root, ptr %slot
  %restored = load volatile ptr addrspace(1), ptr %slot
  %value = load i64, ptr addrspace(1) %restored
  ret i64 %value
failure:
  call void @tick() #2
  ret i64 -9
outside:
  ret i64 -1
}
attributes #0 = { "disable-tail-calls"="true" "frame-pointer"="all" }
attributes #1 = { "statepoint-id"="7" }
attributes #2 = { "statepoint-id"="8" }
!0 = !{i64 7, i64 0, i64 0, i64 0}
