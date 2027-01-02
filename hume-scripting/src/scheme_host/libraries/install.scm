;;; (hume install) declarations; see libraries/install.rs.
(import (scheme base))
(export call-with-file-lock)
(begin
  (define (call-with-file-lock path proc)
    (and (%try-lock-file! path)
         (dynamic-wind
           (lambda () #t)
           (lambda () (proc))
           (lambda () (%unlock-file!))))))
