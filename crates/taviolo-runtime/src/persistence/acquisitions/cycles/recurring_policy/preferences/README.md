# Whole-cadence cycle observation codec

Owns the complete canonical storage-kind2 representation used by the parent
cycle preference SDK. The existing sibling kind1 codec remains frozen.

The codec retains interval fields or a complete canonical desired calendar
definition, never both, with the original context, supported profile kind,
parallelism, independent bounds, origins and bounded ancestry. It reuses the
existing calendar definition codec and pure core preference validation. Its
8192-byte native BLOB is not a public wire contract or an execution permit.

The parent binds observations through the existing acquisition owner and held
transaction. It performs no schedule adoption, provider call or timer work.
