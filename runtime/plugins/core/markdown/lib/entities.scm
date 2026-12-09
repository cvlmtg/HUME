;;; core:markdown — entities.scm. See docs/elements.md.

(define md-preview/named-entities
  (hashmap (make-default-comparator)
           "amp" "&" "lt" "<" "gt" ">" "quot" "\"" "apos" "'"
           "nbsp" (string (integer->char #xA0)) "copy" "©" "reg" "®" "trade" "™"
           "mdash" "—" "ndash" "–" "hellip" "…"))

(define (md-preview/code-point body)
  (if (or (string-prefix? "#x" body) (string-prefix? "#X" body))
      (string->number (string-copy body 2) 16)
      (string->number (string-copy body 1) 10)))

(define (md-preview/shown-char n)
  (and (integer? n)
       (< #x1F n)
       (not (and (<= #x7F n) (<= n #x9F)))
       (not (and (<= #xD800 n) (<= n #xDFFF)))
       (<= n #x10FFFF)
       (string (integer->char n))))

(define (md-preview/entity-text source)
  (let ([body (substring source 1 (- (string-length source) 1))])
    (if (string-prefix? "#" body)
        (md-preview/shown-char (md-preview/code-point body))
        (hashmap-ref/default md-preview/named-entities body #f))))
