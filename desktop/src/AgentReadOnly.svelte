<script lang="ts">
  import AgentConnection from './AgentConnection.svelte'
  let { ready }: { ready: boolean } = $props()
</script>

<main class="content">
  <section class="panel">
    <div class="page-heading"><h1>Agent 只读</h1></div>
    <p class="hint">此窗口只读取状态，不提供设置、安装、发现设备或固件操作。打开窗口不会自动连接。</p>
    {#if ready}
      <AgentConnection supported={true} showReplay={false} />
    {:else}
      <p role="status">未加载有效的本地连接配置。没有尝试连接设备。</p>
    {/if}
  </section>
</main>
