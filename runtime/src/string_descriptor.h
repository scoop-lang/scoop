#ifndef SCOOP_STRING_DESCRIPTOR_H
#define SCOOP_STRING_DESCRIPTOR_H
#include "scoop_rt.h"
#ifdef __wasi__
extern const ScoopTypeDescriptor *const scoop_td_String;
#define SCOOP_STRING_DESCRIPTOR (scoop_td_String)
#else
extern const ScoopTypeDescriptor scoop_td_String;
#define SCOOP_STRING_DESCRIPTOR (&scoop_td_String)
#endif
#endif
