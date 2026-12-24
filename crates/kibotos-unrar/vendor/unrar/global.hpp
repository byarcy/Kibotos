#ifndef _RAR_GLOBAL_
#define _RAR_GLOBAL_

#ifdef INCLUDEGLOBAL
  #define EXTVAR
#else
  #define EXTVAR extern
#endif

// Kibotos: one per thread, so archives open at the same time do not share it.
EXTVAR thread_local ErrorHandler ErrHandler;



#endif
